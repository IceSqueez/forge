use crate::engine::error::EngineError;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use forge_events::{Event, EventSource};
use forge_storage::{
    ActionRepo, MissedRunPolicy, RunRefusal, ScheduledRun, ScheduledRunId, ScheduledRunOutcome,
    ScheduledRunRepo, ScheduledRunState, StorageError,
};
use forge_types::{Action, ActionId, EventId, QueueId};
use serde_json::json;
use tracing::{info, warn};

use super::origin::ScheduledOrigin;
use super::provenance::{initial_args, lateness};
use crate::engine::catalog::Catalog;
use crate::{QueueAdmission, QueueSchedulerHandle, SchedulerRequest};
use forge_bus::EventBus;
use forge_types::WallClock;

pub const SCHEDULED_RUN_DUE_KIND: &str = "scheduled_run.due";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandOff {
    Dispatched,
    Skipped(RunRefusal),
    Failed(RunRefusal),
    WaitingForQueue(RunRefusal),
    NotPending,
}

pub(super) type QueueHolds = HashMap<QueueId, RunRefusal>;

enum Target {
    Ready(Arc<Action>),
    Refused(HandOff),
}

pub(super) struct HandOffPath {
    pub(super) repo: Arc<dyn ScheduledRunRepo>,
    pub(super) catalog: Arc<Catalog>,
    pub(super) actions: Arc<dyn ActionRepo>,
    pub(super) queues: QueueSchedulerHandle,
    pub(super) bus: Arc<EventBus>,
    pub(super) clock: Arc<dyn WallClock>,
}

impl HandOffPath {
    pub(super) async fn due(
        &self,
        run: ScheduledRun,
        holds: &mut QueueHolds,
    ) -> Result<HandOff, StorageError> {
        let now = self.clock.now();
        let late = lateness(run.spec.due_at, now);
        if let MissedRunPolicy::SkipIfLateBy(tolerance) = run.spec.missed_run_policy
            && late > tolerance
        {
            let skipped = self
                .repo
                .settle(
                    run.id,
                    ScheduledRunOutcome::Skipped,
                    Some(RunRefusal::Missed),
                    now,
                )
                .await?;
            if !skipped {
                return Ok(HandOff::NotPending);
            }
            info!(
                scheduled_run = run.id.get(),
                late_secs = late.as_secs(),
                "scheduled run skipped: missed by more than its late tolerance"
            );
            return Ok(HandOff::Skipped(RunRefusal::Missed));
        }
        self.claim_and_hand_off(&run, late, holds).await
    }

    pub(super) async fn now(&self, id: ScheduledRunId) -> Result<HandOff, StorageError> {
        let pending = self
            .repo
            .get(id)
            .await?
            .filter(|run| run.state == ScheduledRunState::Pending);
        let Some(run) = pending else {
            return Ok(HandOff::NotPending);
        };
        self.claim_and_hand_off(&run, Duration::ZERO, &mut QueueHolds::new())
            .await
    }

    async fn claim_and_hand_off(
        &self,
        pending: &ScheduledRun,
        late: Duration,
        holds: &mut QueueHolds,
    ) -> Result<HandOff, StorageError> {
        let target = self.resolve(pending.spec.target_action_id).await;
        if let Target::Ready(action) = &target
            && let Some(reason) = self.queue_hold(action, holds).await
        {
            return Ok(HandOff::WaitingForQueue(reason));
        }
        let Some(run) = self.repo.claim(pending.id, self.clock.now()).await? else {
            return Ok(HandOff::NotPending);
        };
        let outcome = match target {
            Target::Ready(action) => self.admit(&run, &action, late).await,
            Target::Refused(outcome) => outcome,
        };
        match outcome {
            HandOff::Dispatched | HandOff::WaitingForQueue(_) | HandOff::NotPending => {}
            HandOff::Skipped(reason) => {
                self.settle(&run, ScheduledRunOutcome::Skipped, reason)
                    .await
            }
            HandOff::Failed(reason) => self.settle(&run, ScheduledRunOutcome::Failed, reason).await,
        }
        Ok(outcome)
    }

    async fn queue_hold(&self, action: &Action, holds: &mut QueueHolds) -> Option<RunRefusal> {
        if action.bypass_pause {
            return None;
        }
        if let Some(reason) = holds.get(&action.queue_id) {
            return Some(*reason);
        }
        let reason = self
            .queues
            .intake_refusal(action.queue_id, false)
            .await
            .ok()
            .flatten()?;
        holds.insert(action.queue_id, reason);
        Some(reason)
    }

    async fn admit(&self, run: &ScheduledRun, action: &Action, late: Duration) -> HandOff {
        let trigger_event_id = self.record_due(run, late);
        let request = SchedulerRequest {
            queue_id: action.queue_id,
            action_id: action.id,
            trigger_event_id,
            trigger_kind: None,
            manual_test: false,
            initial_args: initial_args(run, late),
            admission: QueueAdmission::from(action),
        };
        match self.queues.admit(request, ScheduledOrigin::of(run)).await {
            Ok(()) => {
                info!(
                    scheduled_run = run.id.get(),
                    action = %action.id,
                    late_secs = late.as_secs(),
                    "scheduled run handed off to its queue"
                );
                HandOff::Dispatched
            }
            Err(refusal) => HandOff::Failed(refusal_reason(&refusal)),
        }
    }

    async fn resolve(&self, action_id: ActionId) -> Target {
        match self.catalog.current().await {
            Ok(snapshot) => {
                if let Some(action) = snapshot.action(action_id) {
                    return Target::Ready(Arc::clone(action));
                }
            }
            Err(e) => {
                warn!(error = %e, "scheduled run: action catalog unavailable");
                return Target::Refused(HandOff::Failed(RunRefusal::ActionsUnavailable));
            }
        }
        match self.actions.get(action_id).await {
            Ok(Some(_)) => Target::Refused(HandOff::Skipped(RunRefusal::ActionDisabled)),
            Ok(None) => Target::Refused(HandOff::Failed(RunRefusal::ActionNotFound)),
            Err(e) => {
                warn!(error = %e, "scheduled run: action lookup failed");
                Target::Refused(HandOff::Failed(RunRefusal::ActionsUnavailable))
            }
        }
    }

    fn record_due(&self, run: &ScheduledRun, late: Duration) -> EventId {
        let payload = json!({
            "scheduled_run_id": run.id.get(),
            "action_id": run.spec.target_action_id.to_string(),
            "late_seconds": late.as_secs(),
        });
        let mut event = match run.spec.trigger_event_id {
            Some(cause) => {
                Event::child_of(EventSource::Core, SCHEDULED_RUN_DUE_KIND, payload, cause)
            }
            None => Event::new(EventSource::Core, SCHEDULED_RUN_DUE_KIND, payload),
        };
        event.replay = run.spec.replay;
        event.data_origin = run.spec.data_origin;
        let id = event.id;
        self.bus.record(event);
        id
    }

    async fn settle(&self, run: &ScheduledRun, outcome: ScheduledRunOutcome, reason: RunRefusal) {
        warn!(
            scheduled_run = run.id.get(),
            action = %run.spec.target_action_id,
            %reason,
            "scheduled run not handed off"
        );
        let settled = self
            .repo
            .settle(run.id, outcome, Some(reason), self.clock.now())
            .await;
        if let Err(e) = settled {
            warn!(scheduled_run = run.id.get(), error = %e, "could not record the scheduled run outcome");
        }
    }
}

fn refusal_reason(refusal: &EngineError) -> RunRefusal {
    match refusal {
        EngineError::QueueRefused(reason) => *reason,
        EngineError::QueueNotFound(_) => RunRefusal::QueueNotFound,
        _ => RunRefusal::QueuesClosed,
    }
}
