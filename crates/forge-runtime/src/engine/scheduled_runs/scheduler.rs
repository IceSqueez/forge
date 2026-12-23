use crate::engine::error::EngineError;
use std::sync::Arc;
use std::time::Duration;

use forge_net::TaskOwner;
use forge_storage::{
    ActionRepo, CatalogChanges, CatalogRevision, RunRefusal, ScheduledRunRepo, ScheduledRunSpec,
};
use time::OffsetDateTime;
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

use super::catch_up::CatchUpSettle;
use super::hand_off::{HandOff, HandOffPath, QueueHolds};
use super::handle::{Command, ScheduledRunsHandle};
use super::limits::{
    CATCH_UP_SETTLE_LIMIT, MAX_PENDING_SCHEDULED_RUNS, MAX_PENDING_SCHEDULED_RUNS_PER_ACTION,
    WALL_CLOCK_RECHECK,
};
use super::request::{ScheduleRequest, ScheduledPlacement};
use super::waiting::WaitingRuns;
use crate::QueueSchedulerHandle;
use crate::engine::catalog::Catalog;
use forge_bus::EventBus;
use forge_types::{DataOrigin, EventId, WallClock};

const COMMAND_CAPACITY: usize = 64;

pub struct ScheduledRunsParts {
    pub repo: Arc<dyn ScheduledRunRepo>,
    pub revision: CatalogRevision,
    pub catalog: Arc<Catalog>,
    pub actions: Arc<dyn ActionRepo>,
    pub queues: QueueSchedulerHandle,
    pub bus: Arc<EventBus>,
    pub clock: Arc<dyn WallClock>,
    pub catch_up: CatchUpSettle,
}

pub(crate) struct ScheduledRunsStartParts {
    pub revision: CatalogRevision,
    pub catalog: Arc<Catalog>,
    pub actions: Arc<dyn ActionRepo>,
    pub queues: QueueSchedulerHandle,
    pub bus: Arc<EventBus>,
    pub catch_up: CatchUpSettle,
}

pub(crate) struct ScheduledRunsStart {
    repo: Arc<dyn ScheduledRunRepo>,
    clock: Arc<dyn WallClock>,
    commands: mpsc::Receiver<Command>,
    waiting: watch::Sender<WaitingRuns>,
    tasks: TaskOwner,
}

struct ScheduledRunsTask {
    repo: Arc<dyn ScheduledRunRepo>,
    actions: Arc<dyn ActionRepo>,
    clock: Arc<dyn WallClock>,
    path: HandOffPath,
    next_due: Option<OffsetDateTime>,
    retry_at: Option<OffsetDateTime>,
    waiting: watch::Sender<WaitingRuns>,
}

pub(crate) fn reserve_scheduled_runs(
    repo: Arc<dyn ScheduledRunRepo>,
    clock: Arc<dyn WallClock>,
) -> (ScheduledRunsHandle, ScheduledRunsStart) {
    let (commands_tx, commands) = mpsc::channel(COMMAND_CAPACITY);
    let (waiting, waiting_rx) = watch::channel(WaitingRuns::new());
    let tasks = TaskOwner::new();
    let handle = ScheduledRunsHandle::new(
        commands_tx,
        Arc::clone(&repo),
        Arc::clone(&clock),
        waiting_rx,
        tasks.clone(),
    );
    let start = ScheduledRunsStart {
        repo,
        clock,
        commands,
        waiting,
        tasks,
    };
    (handle, start)
}

impl ScheduledRunsStart {
    pub(crate) fn start(self, parts: ScheduledRunsStartParts) {
        let Self {
            repo,
            clock,
            commands,
            waiting,
            tasks,
        } = self;
        let ScheduledRunsStartParts {
            revision,
            catalog,
            actions,
            queues,
            bus,
            catch_up,
        } = parts;
        let changes = revision.subscribe();
        let intake_changes = queues.intake_changes();
        let task = ScheduledRunsTask {
            repo: Arc::clone(&repo),
            actions: Arc::clone(&actions),
            clock: Arc::clone(&clock),
            path: HandOffPath {
                repo,
                catalog,
                actions,
                queues,
                bus,
                clock,
            },
            next_due: None,
            retry_at: None,
            waiting,
        };
        let stop = tasks.clone();
        tasks.spawn(async move {
            task.run(commands, changes, intake_changes, catch_up, &stop)
                .await;
        });
    }
}

pub fn spawn_scheduled_runs(parts: ScheduledRunsParts) -> ScheduledRunsHandle {
    let ScheduledRunsParts {
        repo,
        revision,
        catalog,
        actions,
        queues,
        bus,
        clock,
        catch_up,
    } = parts;
    let (handle, start) = reserve_scheduled_runs(repo, clock);
    start.start(ScheduledRunsStartParts {
        revision,
        catalog,
        actions,
        queues,
        bus,
        catch_up,
    });
    handle
}

impl ScheduledRunsTask {
    async fn run(
        mut self,
        mut commands: mpsc::Receiver<Command>,
        mut changes: CatalogChanges,
        mut intake_changes: watch::Receiver<()>,
        catch_up: CatchUpSettle,
        stop: &TaskOwner,
    ) {
        self.refresh_next_due().await;
        let mut settling = Box::pin(catch_up.wait(CATCH_UP_SETTLE_LIMIT));
        let mut settled = false;
        let mut commands_open = true;
        let mut revisions_open = true;
        let mut intake_open = true;
        loop {
            let pause = self.pause_before_next_check();
            let waiting_for_queue = !self.waiting.borrow().is_empty();
            tokio::select! {
                biased;
                () = stop.stopped() => return,
                command = commands.recv(), if commands_open => match command {
                    Some(command) => self.serve(command).await,
                    None => commands_open = false,
                },
                revision = changes.changed(), if revisions_open => match revision {
                    Some(_) => self.refresh_next_due().await,
                    None => revisions_open = false,
                },
                intake = intake_changes.changed(), if intake_open && waiting_for_queue => match intake {
                    Ok(()) => self.dispatch_due().await,
                    Err(_) => intake_open = false,
                },
                in_time = &mut settling, if !settled => {
                    settled = true;
                    if !in_time {
                        info!("scheduled runs: integrations still connecting after the settle limit, catching up anyway");
                    }
                    self.dispatch_due().await;
                },
                () = sleep_for(pause), if settled => self.dispatch_due().await,
            }
        }
    }

    async fn serve(&mut self, command: Command) {
        match command {
            Command::Schedule(request, reply) => {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the requester may stop waiting for the reply"
                )]
                let _ = reply.send(self.schedule(*request).await);
            }
            Command::RunNow(id, reply) => {
                let handed = self.path.now(id).await.map_err(EngineError::from);
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the requester may stop waiting for the reply"
                )]
                let _ = reply.send(handed);
            }
        }
    }

    async fn schedule(
        &mut self,
        request: ScheduleRequest,
    ) -> Result<ScheduledPlacement, EngineError> {
        let Some(target) = self.actions.get(request.target_action_id).await? else {
            return Err(EngineError::ScheduleUnknownAction);
        };
        let causes = [request.cause, request.trigger_event_id];
        let replay = causes
            .into_iter()
            .flatten()
            .any(|event_id| self.path.bus.rehearsal_of(event_id).is_some());
        let data_origin = self.data_origin_through(causes);
        let spec = request.into_spec(self.clock.now(), target.name, replay, data_origin)?;
        self.check_caps(&spec).await?;
        let placement = self.repo.schedule(&spec).await?;
        Ok(ScheduledPlacement {
            id: placement.id,
            due_at: spec.due_at,
            superseded: placement.superseded,
        })
    }

    fn data_origin_through(&self, causes: [Option<EventId>; 2]) -> DataOrigin {
        let mut causes = causes.into_iter().flatten().peekable();
        if causes.peek().is_none() {
            return DataOrigin::Local;
        }
        causes
            .map(|event_id| self.path.bus.data_origin_of(event_id))
            .find(|origin| *origin != DataOrigin::Unattributed)
            .unwrap_or(DataOrigin::Unattributed)
    }

    async fn check_caps(&self, spec: &ScheduledRunSpec) -> Result<(), EngineError> {
        let pending = self.repo.count_pending().await?;
        let for_action = self
            .repo
            .count_pending_for_action(spec.target_action_id)
            .await?;
        if pending < MAX_PENDING_SCHEDULED_RUNS
            && for_action < MAX_PENDING_SCHEDULED_RUNS_PER_ACTION
        {
            return Ok(());
        }
        let replaced = match spec.key.as_deref() {
            Some(key) => self
                .repo
                .list_pending()
                .await?
                .into_iter()
                .find(|run| run.spec.key.as_deref() == Some(key)),
            None => None,
        };
        let freed = u64::from(replaced.is_some());
        let freed_for_action = u64::from(
            replaced.is_some_and(|run| run.spec.target_action_id == spec.target_action_id),
        );
        if pending.saturating_sub(freed) >= MAX_PENDING_SCHEDULED_RUNS {
            return Err(EngineError::PendingCapReached);
        }
        if for_action.saturating_sub(freed_for_action) >= MAX_PENDING_SCHEDULED_RUNS_PER_ACTION {
            return Err(EngineError::ActionPendingCapReached);
        }
        Ok(())
    }

    async fn fail_unreadable(&self, now: OffsetDateTime) {
        match self
            .repo
            .fail_unreadable_due(now, RunRefusal::Unreadable)
            .await
        {
            Ok(failed) => {
                for id in failed {
                    warn!(
                        scheduled_run = id.get(),
                        "scheduled run failed: its stored row cannot be read"
                    );
                }
            }
            Err(e) => warn!(error = %e, "scheduled runs: could not fail unreadable items"),
        }
    }

    async fn refresh_next_due(&mut self) {
        match self.repo.next_due().await {
            Ok(next_due) => {
                let now = self.clock.now();
                if next_due.is_none_or(|due| due > now) {
                    self.retry_at = None;
                    self.publish_waiting(WaitingRuns::new());
                }
                self.next_due = next_due;
            }
            Err(e) => {
                warn!(error = %e, "scheduled runs: could not read the next due time");
                let now = self.clock.now();
                self.next_due = Some(now);
                self.retry_at = Some(now + WALL_CLOCK_RECHECK);
            }
        }
    }

    fn pause_before_next_check(&self) -> Option<Duration> {
        let due = self.next_due?;
        let now = self.clock.now();
        let until_due = until(now, due);
        let until_retry = self
            .retry_at
            .map_or(Duration::ZERO, |retry| until(now, retry));
        Some(until_due.max(until_retry).min(WALL_CLOCK_RECHECK))
    }

    fn publish_waiting(&self, runs: WaitingRuns) {
        self.waiting.send_if_modified(|waiting| {
            if *waiting == runs {
                return false;
            }
            for id in runs.difference(waiting) {
                info!(
                    scheduled_run = id.get(),
                    "scheduled run is due but its queue is not accepting runs, waiting"
                );
            }
            *waiting = runs;
            true
        });
    }

    async fn dispatch_due(&mut self) {
        let now = self.clock.now();
        if self.next_due.is_none_or(|due| due > now) {
            return;
        }
        self.fail_unreadable(now).await;
        match self.repo.list_due(now).await {
            Ok(due) => {
                let mut holds = QueueHolds::new();
                let mut waiting = WaitingRuns::new();
                for run in due {
                    let id = run.id;
                    match self.path.due(run, &mut holds).await {
                        Ok(HandOff::WaitingForQueue(_)) => {
                            waiting.insert(id);
                        }
                        Ok(_) => {}
                        Err(e) => {
                            warn!(scheduled_run = id.get(), error = %e, "scheduled run could not be handed off");
                        }
                    }
                }
                self.publish_waiting(waiting);
            }
            Err(e) => warn!(error = %e, "scheduled runs: could not list due items"),
        }
        self.refresh_next_due().await;
        self.retry_at = self
            .next_due
            .filter(|due| *due <= now)
            .map(|_| now + WALL_CLOCK_RECHECK);
    }
}

fn until(now: OffsetDateTime, instant: OffsetDateTime) -> Duration {
    Duration::try_from(instant - now).unwrap_or(Duration::ZERO)
}

async fn sleep_for(pause: Option<Duration>) {
    match pause {
        Some(pause) => tokio::time::sleep(pause).await,
        None => std::future::pending().await,
    }
}
