use std::collections::HashSet;
use std::sync::Arc;

use forge_storage::{
    ActionRepo, ActionTelemetry, HistoryRepo, QueueRepo, StorageError, TriggerChanges,
    TriggerInstanceRepo,
};
use forge_types::{
    Action, ActionId, ExecutionContext, SubActionOutcome, TriggerInstance, TriggerInstanceId,
};
use time::OffsetDateTime;

#[derive(Debug, Clone)]
pub struct ActionSummary {
    pub id: ActionId,
    pub name: String,
    pub enabled: bool,
    pub sub_action_count: u16,
    pub group: Option<String>,
    pub queue_name: String,
    pub runs_24h: u32,
}

#[derive(Debug, Clone)]
pub struct ActionDetail {
    pub action: Action,
    pub trigger_instances: Vec<TriggerInstance>,
    pub sub_action_avg_ms: Vec<Option<u64>>,
    pub last_step_outcomes: Vec<Option<SubActionOutcome>>,
}

const RUN_STATS_WINDOW: time::Duration = time::Duration::DAY;
const DETAIL_HISTORY_RUNS: u32 = 20;

pub struct ActionsService {
    actions: Arc<dyn ActionRepo>,
    queues: Arc<dyn QueueRepo>,
    history: Arc<dyn HistoryRepo>,
    trigger_instances: Arc<dyn TriggerInstanceRepo>,
}

impl ActionsService {
    pub fn new(
        actions: Arc<dyn ActionRepo>,
        queues: Arc<dyn QueueRepo>,
        history: Arc<dyn HistoryRepo>,
        trigger_instances: Arc<dyn TriggerInstanceRepo>,
    ) -> Self {
        Self {
            actions,
            queues,
            history,
            trigger_instances,
        }
    }

    pub async fn list_summaries(&self) -> Result<Vec<ActionSummary>, StorageError> {
        let actions = self.actions.list().await?;
        let all_queues = self.queues.list().await?;
        let since = OffsetDateTime::now_utc() - RUN_STATS_WINDOW;
        let stats = self.history.stats_summary(since).await?;

        let mut summaries = Vec::with_capacity(actions.len());
        for action in actions {
            let queue_name = all_queues
                .iter()
                .find(|q| q.id == action.queue_id)
                .or_else(|| all_queues.iter().find(|q| q.is_default()))
                .map(|q| q.name.clone())
                .unwrap_or_default();

            let runs_24h = stats.get(&action.id).map_or(0, |s| s.runs_24h);

            summaries.push(ActionSummary {
                id: action.id,
                group: action.group.clone(),
                name: action.name,
                enabled: action.enabled,
                sub_action_count: u16::try_from(action.sub_actions.len()).unwrap_or(u16::MAX),
                queue_name,
                runs_24h,
            });
        }
        Ok(summaries)
    }

    pub async fn load_detail(&self, id: ActionId) -> Result<ActionDetail, StorageError> {
        let action = self
            .actions
            .get(id)
            .await?
            .ok_or_else(|| StorageError::NotFound {
                key: id.to_string(),
            })?;
        let trigger_instances = self.trigger_instances.list_for_action(id).await?;
        let recent = self
            .history
            .recent_for_action(id, DETAIL_HISTORY_RUNS)
            .await?;
        let sub_action_avg_ms = compute_sub_action_averages(&recent, action.sub_actions.len());
        let last_step_outcomes = compute_last_step_outcomes(&recent, action.sub_actions.len());

        Ok(ActionDetail {
            action,
            trigger_instances,
            sub_action_avg_ms,
            last_step_outcomes,
        })
    }

    pub async fn recent_runs(
        &self,
        id: ActionId,
        limit: u32,
    ) -> Result<Vec<ExecutionContext>, StorageError> {
        self.history.recent_for_action(id, limit).await
    }

    pub async fn load_telemetry(&self, id: ActionId) -> Result<ActionTelemetry, StorageError> {
        self.actions.telemetry(id).await
    }

    pub async fn list_linkable_triggers(
        &self,
        action_id: ActionId,
    ) -> Result<Vec<TriggerInstance>, StorageError> {
        let linked: HashSet<TriggerInstanceId> = self
            .trigger_instances
            .list_for_action(action_id)
            .await?
            .into_iter()
            .map(|instance| instance.id)
            .collect();
        let available = self
            .trigger_instances
            .list_user_defined()
            .await?
            .into_iter()
            .filter(|instance| !linked.contains(&instance.id))
            .collect();
        Ok(available)
    }

    pub async fn link_trigger_instance(
        &self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
    ) -> Result<(), StorageError> {
        self.trigger_instances
            .link_action(action_id, instance_id)
            .await
    }

    pub async fn create_linked_trigger(
        &self,
        action_id: ActionId,
        instance: TriggerInstance,
    ) -> Result<(), StorageError> {
        let instance_id = instance.id;
        self.trigger_instances
            .apply_changes(&TriggerChanges {
                saved: vec![instance],
                linked: vec![(action_id, instance_id)],
                ..TriggerChanges::default()
            })
            .await
    }

    pub async fn unlink_trigger_instance(
        &self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
    ) -> Result<(), StorageError> {
        self.trigger_instances
            .unlink_action(action_id, instance_id)
            .await
            .map(|_| ())
    }
}

fn compute_sub_action_averages(
    history: &[forge_types::ExecutionContext],
    sub_action_count: usize,
) -> Vec<Option<u64>> {
    let mut sums: Vec<u64> = vec![0; sub_action_count];
    let mut counts: Vec<u64> = vec![0; sub_action_count];
    for ctx in history {
        for t in &ctx.telemetry {
            if let Some(index) = t.position.top_level().filter(|i| *i < sub_action_count) {
                sums[index] += t.duration_ms;
                counts[index] += 1;
            }
        }
    }
    sums.iter()
        .zip(counts.iter())
        .map(|(s, c)| if *c > 0 { Some(s / c) } else { None })
        .collect()
}

fn compute_last_step_outcomes(
    history: &[forge_types::ExecutionContext],
    sub_action_count: usize,
) -> Vec<Option<forge_types::SubActionOutcome>> {
    let mut outcomes: Vec<Option<forge_types::SubActionOutcome>> = vec![None; sub_action_count];
    if let Some(latest) = history.first() {
        for t in &latest.telemetry {
            if let Some(index) = t.position.top_level().filter(|i| *i < sub_action_count) {
                outcomes[index] = Some(t.outcome.clone());
            }
        }
    }
    outcomes
}
