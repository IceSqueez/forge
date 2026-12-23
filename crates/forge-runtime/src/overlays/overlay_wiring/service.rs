use std::sync::Arc;

use forge_registry::SubActionRegistry;
use forge_storage::{
    ActionRepo, OverlayId, QueueRepo, StorageError, TriggerInstanceRepo, TriggerWiring,
};
use forge_types::{Action, ActionId, TriggerInstance};

use super::plan::{
    OverlayWiringError, OverlayWiringOutcome, OverlayWiringPlan, OverlayWiringPreview,
    OverlayWiringRecords, OverlayWiringRefusal, OverlayWiringRequest, PlannedAction,
    PlannedTrigger, WiringTarget, assemble, chosen_queue_id, ensure_eligible, extended, new_action,
    new_action_name, new_trigger, send_step,
};
use crate::overlays::overlay_targets::feeds_overlay;

#[derive(Debug, Clone)]
pub struct OverlayFeed {
    pub action_id: ActionId,
    pub action_name: String,
    pub action_enabled: bool,
    pub triggers: Vec<TriggerInstance>,
}

pub struct OverlayWiringService {
    actions: Arc<dyn ActionRepo>,
    queues: Arc<dyn QueueRepo>,
    trigger_instances: Arc<dyn TriggerInstanceRepo>,
    wiring_turn: tokio::sync::Mutex<()>,
}

impl OverlayWiringService {
    pub fn new(
        actions: Arc<dyn ActionRepo>,
        queues: Arc<dyn QueueRepo>,
        trigger_instances: Arc<dyn TriggerInstanceRepo>,
    ) -> Self {
        Self {
            actions,
            queues,
            trigger_instances,
            wiring_turn: tokio::sync::Mutex::new(()),
        }
    }

    pub async fn overlay_feeds(
        &self,
        overlay: &OverlayId,
        sub_actions: &SubActionRegistry,
    ) -> Result<Vec<OverlayFeed>, StorageError> {
        let mut links = self.trigger_instances.instances_by_action().await?;
        let mut feeds = Vec::new();
        for action in self.actions.list().await? {
            if !feeds_overlay(&action.sub_actions, sub_actions, overlay.as_str()) {
                continue;
            }
            let triggers = links.remove(&action.id).unwrap_or_default();
            feeds.push(OverlayFeed {
                action_id: action.id,
                action_name: action.name,
                action_enabled: action.enabled,
                triggers,
            });
        }
        Ok(feeds)
    }

    pub async fn overlay_wired_to(
        &self,
        overlay: &OverlayId,
        trigger_kind_id: &str,
        sub_actions: &SubActionRegistry,
    ) -> Result<Option<ActionId>, StorageError> {
        Ok(self
            .overlay_feeds(overlay, sub_actions)
            .await?
            .into_iter()
            .find(|feed| {
                feed.triggers
                    .iter()
                    .any(|instance| instance.kind_id == trigger_kind_id)
            })
            .map(|feed| feed.action_id))
    }

    pub async fn plan_overlay_wiring(
        &self,
        request: OverlayWiringRequest<'_>,
        sub_actions: &SubActionRegistry,
    ) -> Result<OverlayWiringPreview, OverlayWiringError> {
        let OverlayWiringRequest {
            overlay,
            kind,
            trigger,
            target,
            content,
        } = request;
        ensure_eligible(overlay, kind)?;
        let step = send_step(overlay, kind, content);

        match target {
            WiringTarget::NewAction { name, queue_id } => {
                let name = new_action_name(&name)?;
                let queue_id = chosen_queue_id(queue_id);
                let queue = self
                    .queues
                    .get(queue_id)
                    .await?
                    .ok_or(OverlayWiringRefusal::QueueMissing { queue_id })?;
                let action = new_action(name, queue_id, step.clone());
                Ok(OverlayWiringPreview::Ready(Box::new(assemble(
                    overlay,
                    trigger.id(),
                    PlannedAction::Create { action, queue },
                    Some(step),
                    PlannedTrigger::Create(new_trigger(overlay, trigger)),
                ))))
            }
            WiringTarget::ExistingAction(action_id) => {
                let current = self
                    .current_wiring_state(action_id, &overlay.id, trigger.id(), sub_actions)
                    .await?;
                if current.already_wired {
                    return Ok(OverlayWiringPreview::AlreadyWired { action_id });
                }
                let planned_trigger = match current.linked_instance {
                    Some(instance) => PlannedTrigger::Reuse(instance),
                    None => PlannedTrigger::Create(new_trigger(overlay, trigger)),
                };
                let added_step = (!current.feeds_overlay).then_some(step);
                let action = match &added_step {
                    Some(step) => extended(current.action, step.clone()),
                    None => current.action,
                };
                Ok(OverlayWiringPreview::Ready(Box::new(assemble(
                    overlay,
                    trigger.id(),
                    PlannedAction::Extend { action },
                    added_step,
                    planned_trigger,
                ))))
            }
        }
    }

    pub async fn commit_overlay_wiring(
        &self,
        plan: &OverlayWiringPlan,
        sub_actions: &SubActionRegistry,
    ) -> Result<OverlayWiringOutcome, OverlayWiringError> {
        let _one_wiring_at_a_time = self.wiring_turn.lock().await;

        let wiring = match self.wiring_to_write(plan, sub_actions).await {
            Ok(Ok(wiring)) => wiring,
            Ok(Err(action_id)) => return Ok(OverlayWiringOutcome::AlreadyWired { action_id }),
            Err(OverlayWiringError::Storage(source)) => {
                return Err(OverlayWiringError::NothingWritten { source });
            }
            Err(error) => return Err(error),
        };

        if let Err(source) = self.trigger_instances.commit_overlay_wiring(&wiring).await {
            return Err(OverlayWiringError::NothingWritten { source });
        }

        Ok(OverlayWiringOutcome::Wired(OverlayWiringRecords {
            action_id: wiring.action.id,
            action_created: matches!(plan.action(), PlannedAction::Create { .. }),
            trigger_instance_id: plan.trigger().instance().id,
            trigger_created: wiring.instance.is_some(),
        }))
    }

    async fn wiring_to_write(
        &self,
        plan: &OverlayWiringPlan,
        sub_actions: &SubActionRegistry,
    ) -> Result<Result<TriggerWiring, ActionId>, OverlayWiringError> {
        match plan.action() {
            PlannedAction::Create { action, .. } => {
                if self.queues.get(action.queue_id).await?.is_none() {
                    return Err(OverlayWiringRefusal::QueueMissing {
                        queue_id: action.queue_id,
                    }
                    .into());
                }
                let PlannedTrigger::Create(instance) = plan.trigger() else {
                    return Err(OverlayWiringRefusal::PlanOutdated.into());
                };
                Ok(Ok(TriggerWiring {
                    action: action.clone(),
                    instance: Some(instance.clone()),
                }))
            }
            PlannedAction::Extend { action } => {
                let current = self
                    .current_wiring_state(
                        action.id,
                        plan.overlay_id(),
                        plan.trigger_kind_id(),
                        sub_actions,
                    )
                    .await?;
                if current.already_wired {
                    return Ok(Err(action.id));
                }
                let instance = match (plan.trigger(), current.linked_instance) {
                    (PlannedTrigger::Create(planned), None) => Some(planned.clone()),
                    (PlannedTrigger::Reuse(planned), Some(linked)) if planned.id == linked.id => {
                        None
                    }
                    _ => return Err(OverlayWiringRefusal::PlanOutdated.into()),
                };
                let action = match (plan.added_step(), current.feeds_overlay) {
                    (Some(step), false) => extended(current.action, step.clone()),
                    (None, true) => current.action,
                    _ => return Err(OverlayWiringRefusal::PlanOutdated.into()),
                };
                Ok(Ok(TriggerWiring { action, instance }))
            }
        }
    }

    async fn current_wiring_state(
        &self,
        action_id: ActionId,
        overlay: &OverlayId,
        trigger_kind_id: &str,
        sub_actions: &SubActionRegistry,
    ) -> Result<CurrentWiring, OverlayWiringError> {
        let action = self
            .actions
            .get(action_id)
            .await?
            .ok_or(OverlayWiringRefusal::ActionMissing { action_id })?;
        let linked_instance = self
            .trigger_instances
            .list_for_action(action_id)
            .await?
            .into_iter()
            .find(|instance| instance.kind_id == trigger_kind_id);
        let feeds_overlay = feeds_overlay(&action.sub_actions, sub_actions, overlay.as_str());
        let already_wired = linked_instance.is_some() && feeds_overlay;
        Ok(CurrentWiring {
            action,
            linked_instance,
            feeds_overlay,
            already_wired,
        })
    }
}

struct CurrentWiring {
    action: Action,
    linked_instance: Option<TriggerInstance>,
    feeds_overlay: bool,
    already_wired: bool,
}
