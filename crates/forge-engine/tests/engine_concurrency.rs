#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use forge_storage::RunRefusal;
use forge_storage::test_support::MemoryActions;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{
    ActionCancelRegistry, ActionEngineHandle, Catalog, EngineError, ExecutionRequest,
    MAX_PENDING_PER_QUEUE, PendingQuickAction, QueueAdmission, QueueMode, QueueRuntimeState,
    QueueScheduler, QueueSchedulerHandle, RunEnd, SchedulerRequest, WatchedRun,
    spawn_action_engine,
};
use forge_events::Event;
use forge_events::EventSubscription;
use forge_net::TaskShutdown;
use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRegistry, SubActionRunner,
};
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::{ActionRepo, ActionStats, CatalogRevision, HistoryRepo, StorageError};
use forge_types::{
    Action, ActionId, ArgStack, DEFAULT_QUEUE_ID, EventId, ExecutionContext, ExecutionMetadata,
    ExecutionOutcome, Queue, QueueId, SubActionConfig, SubActionOutcome, SubActionStep,
    SubActionTelemetry,
};
use rstest::rstest;
use time::OffsetDateTime;
use tokio::sync::{Notify, mpsc, watch};

const SLOW_KIND_ID: &str = "test.slow";
const INSTANT_KIND_ID: &str = "test.instant";
const PANIC_KIND_ID: &str = "test.panic";
const WAIT_KIND_ID: &str = "test.wait";
const UNTIL_CANCELLED_KIND_ID: &str = "test.until_cancelled";
const FAILING_KIND_ID: &str = "test.fail";
const UNREGISTERED_KIND_ID: &str = "test.unregistered";
const FAILURE_REASON: &str = "scene not found";
const CANCELLED_REASON: &str = "saw the cancel";
const LONG_WAIT: Duration = Duration::from_secs(60);
const SETTLE_ROUNDS: usize = 200;
const RUNTIME_IDLE_TICK: Duration = Duration::from_millis(1);
const QUIET_STEP: Duration = Duration::from_secs(5);
const QUIET_ROUNDS: usize = 4;
const SAVE_DEADLINE: Duration = Duration::from_secs(2);

struct CapturingHistoryRepo {
    saved: mpsc::UnboundedSender<ExecutionContext>,
    gate: watch::Receiver<bool>,
}

impl CapturingHistoryRepo {
    async fn save_one(&self, ctx: &ExecutionContext) -> Result<(), StorageError> {
        let mut gate = self.gate.clone();
        #[expect(
            clippy::let_underscore_must_use,
            reason = "only completion matters here"
        )]
        let _ = gate.wait_for(|open| *open).await;
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self.saved.send(ctx.clone());
        Ok(())
    }
}

#[async_trait]
impl HistoryRepo for CapturingHistoryRepo {
    async fn recent_for_action(
        &self,
        _action_id: ActionId,
        _limit: u32,
    ) -> Result<Vec<ExecutionContext>, StorageError> {
        Ok(Vec::new())
    }
    async fn recent_for_builtin(
        &self,
        _builtin_id: &str,
        _limit: u32,
    ) -> Result<Vec<ExecutionContext>, StorageError> {
        Ok(Vec::new())
    }
    async fn stats_summary(
        &self,
        _since: OffsetDateTime,
    ) -> Result<HashMap<ActionId, ActionStats>, StorageError> {
        Ok(HashMap::new())
    }

    async fn save_batch(
        &self,
        contexts: &[forge_types::ExecutionContext],
    ) -> Result<(), forge_storage::StorageError> {
        for ctx in contexts {
            self.save_one(ctx).await?;
        }
        Ok(())
    }

    async fn recent(
        &self,
        _limit: u32,
    ) -> Result<Vec<forge_types::ExecutionContext>, forge_storage::StorageError> {
        Ok(Vec::new())
    }
}

enum Behavior {
    Gate(watch::Receiver<bool>),
    UntilCancelled(Arc<Notify>),
    WaitUnlessCancelled,
    Instant,
    Panic,
    Fail,
}

struct ScriptedRunner {
    id: &'static str,
    behavior: Behavior,
}

impl StepCatalogEntry for ScriptedRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        self.id
    }
    fn summary(&self) -> &str {
        ""
    }
    fn search_text(&self) -> &str {
        ""
    }
    fn icon_name(&self) -> &str {
        ""
    }
}

#[async_trait]
impl SubActionRunner for ScriptedRunner {
    fn id(&self) -> &str {
        self.id
    }
    fn default_config(&self) -> SubActionConfig {
        SubActionConfig::new()
    }
    fn config_fields(&self) -> Vec<FormField> {
        Vec::new()
    }
    fn validate_config(&self, _config: &SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }
    async fn execute(
        &self,
        _config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id);
        match &self.behavior {
            Behavior::Gate(open) => {
                let mut open = open.clone();
                while !*open.borrow_and_update() {
                    if open.changed().await.is_err() {
                        break;
                    }
                }
            }
            Behavior::UntilCancelled(running) => {
                running.notify_one();
                ctx.cancel.cancelled().await;
                return (
                    timer.failed(forge_types::VerbatimText::new(CANCELLED_REASON).into()),
                    None,
                );
            }
            Behavior::WaitUnlessCancelled => {
                tokio::select! {
                    () = tokio::time::sleep(LONG_WAIT) => {}
                    () = ctx.cancel.cancelled() => {}
                }
            }
            Behavior::Instant => {}
            Behavior::Panic => panic!("scripted runner panic"),
            Behavior::Fail => {
                return (
                    timer.failed(forge_types::VerbatimText::new(FAILURE_REASON).into()),
                    None,
                );
            }
        }
        (timer.success(), None)
    }
}

struct Rig {
    bus: Arc<EventBus>,
    engine: ActionEngineHandle,
    sched: QueueSchedulerHandle,
    slow_gate: watch::Sender<bool>,
    save_gate: watch::Sender<bool>,
    saved: mpsc::UnboundedReceiver<ExecutionContext>,
    repo: Arc<MemoryActions>,
    until_cancelled_running: Arc<Notify>,
    cancel_registry: Arc<ActionCancelRegistry>,
}

impl Rig {
    fn open_slow_gate(&self) {
        self.slow_gate.send_replace(true);
    }

    async fn next_saved(&mut self) -> ExecutionContext {
        tokio::time::timeout(SAVE_DEADLINE, self.saved.recv())
            .await
            .expect("no run was saved to history in time")
            .expect("history channel closed")
    }
}

fn queue(id: QueueId, concurrency: u32) -> Queue {
    Queue {
        id,
        name: "q".to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::new(concurrency).unwrap(),
    }
}

fn step(kind_id: &str, config: SubActionConfig) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config,
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn action(queue_id: QueueId, steps: Vec<SubActionStep>) -> Action {
    forge_test_support::sequential_action(ActionId::new(), "a", queue_id, steps)
}

fn single(queue_id: QueueId, kind_id: &str) -> Action {
    action(queue_id, vec![step(kind_id, SubActionConfig::new())])
}

fn long_wait_then_instant(queue_id: QueueId) -> Action {
    action(
        queue_id,
        vec![
            step(WAIT_KIND_ID, SubActionConfig::new()),
            step(INSTANT_KIND_ID, SubActionConfig::new()),
        ],
    )
}

async fn rig(queues: Vec<Queue>, actions: &[&Action]) -> Rig {
    let repo = Arc::new(MemoryActions::default());
    for action in actions {
        repo.save(action).await.unwrap();
    }

    let until_cancelled_running = Arc::new(Notify::new());
    let (slow_gate, slow_open) = watch::channel(false);
    let mut registry = SubActionRegistry::new();
    for runner in [
        ScriptedRunner {
            id: SLOW_KIND_ID,
            behavior: Behavior::Gate(slow_open),
        },
        ScriptedRunner {
            id: UNTIL_CANCELLED_KIND_ID,
            behavior: Behavior::UntilCancelled(Arc::clone(&until_cancelled_running)),
        },
        ScriptedRunner {
            id: WAIT_KIND_ID,
            behavior: Behavior::WaitUnlessCancelled,
        },
        ScriptedRunner {
            id: INSTANT_KIND_ID,
            behavior: Behavior::Instant,
        },
        ScriptedRunner {
            id: PANIC_KIND_ID,
            behavior: Behavior::Panic,
        },
        ScriptedRunner {
            id: FAILING_KIND_ID,
            behavior: Behavior::Fail,
        },
    ] {
        registry.register(Box::new(runner)).unwrap();
    }

    let (saved_tx, saved) = mpsc::unbounded_channel();
    let (save_gate, save_open) = watch::channel(true);
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let repo_handle = Arc::clone(&repo);
    let repo: Arc<dyn ActionRepo> = repo;
    let cancel_registry = Arc::new(ActionCancelRegistry::new());
    let mut instances = MockTriggerInstanceRepo::new();
    instances
        .expect_list_for_action()
        .returning(|_| Ok(Vec::new()));
    instances
        .expect_instances_by_action()
        .returning(|| Ok(Default::default()));
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: Catalog::new(
            Arc::clone(&repo),
            Arc::new(instances),
            CatalogRevision::new(),
        ),
        actions: repo,
        history: Arc::new(CapturingHistoryRepo {
            saved: saved_tx,
            gate: save_open,
        }),
        sub_action_registry: Arc::new(registry),
        cancel_registry: Arc::clone(&cancel_registry),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    let sched = QueueScheduler::spawn(engine.clone(), Arc::clone(&bus), queues);
    Rig {
        bus,
        engine,
        sched,
        slow_gate,
        save_gate,
        saved,
        repo: repo_handle,
        until_cancelled_running,
        cancel_registry,
    }
}

fn req(action: &Action) -> SchedulerRequest {
    SchedulerRequest {
        queue_id: action.queue_id,
        action_id: action.id,
        trigger_event_id: EventId::new(),
        trigger_kind: None,
        manual_test: false,
        initial_args: ArgStack::new(),
        admission: QueueAdmission::default(),
    }
}

fn action_id_of(ev: &Event) -> Option<String> {
    ev.payload
        .get("action_id")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
}

fn ids_of(events: &[Event], kind: &str) -> Vec<String> {
    events
        .iter()
        .filter(|ev| ev.kind == kind)
        .filter_map(action_id_of)
        .collect()
}

fn start_of(action: &Action) -> impl FnMut(&Event) -> bool {
    let target = action.id.to_string();
    move |ev| ev.kind == "action.start" && action_id_of(ev).as_deref() == Some(target.as_str())
}

fn done_of(action: &Action) -> impl FnMut(&Event) -> bool {
    let target = action.id.to_string();
    move |ev| ev.kind == "action.done" && action_id_of(ev).as_deref() == Some(target.as_str())
}

fn nth_start(n: usize) -> impl FnMut(&Event) -> bool {
    let mut seen = 0;
    move |ev| {
        if ev.kind == "action.start" {
            seen += 1;
        }
        seen == n
    }
}

async fn events_until(
    sub: &mut EventSubscription,
    mut stop: impl FnMut(&Event) -> bool,
) -> Vec<Event> {
    let mut seen: Vec<Event> = Vec::new();
    let mut quiet = 0;
    loop {
        match tokio::time::timeout(QUIET_STEP, sub.recv()).await {
            Ok(Ok(ev)) => {
                quiet = 0;
                let matched = stop(&ev);
                seen.push(ev);
                if matched {
                    return seen;
                }
            }
            Ok(Err(e)) => panic!("the bus closed before the awaited event: {e}"),
            Err(_) => {
                quiet += 1;
                assert!(
                    quiet < QUIET_ROUNDS,
                    "the bus went quiet before the awaited event, saw {:?}",
                    seen.iter().map(|ev| ev.kind.as_str()).collect::<Vec<_>>()
                );
                tokio::task::yield_now().await;
            }
        }
    }
}

fn drain(sub: &mut EventSubscription) -> Vec<Event> {
    let mut seen = Vec::new();
    while let Some(ev) = sub.try_recv().unwrap() {
        seen.push(ev);
    }
    seen
}

async fn quiesce() {
    tokio::time::sleep(QUIET_STEP).await;
}

async fn state_of(sched: &QueueSchedulerHandle, q_id: QueueId) -> QueueRuntimeState {
    sched
        .queue_states()
        .await
        .unwrap()
        .remove(&q_id)
        .expect("the queue stays registered")
}

async fn settle(
    sched: &QueueSchedulerHandle,
    q_id: QueueId,
    what: &str,
    want: impl Fn(&QueueRuntimeState) -> bool,
) {
    let mut last = None;
    for _ in 0..SETTLE_ROUNDS {
        let state = state_of(sched, q_id).await;
        if want(&state) {
            return;
        }
        last = Some(state);
        tokio::time::sleep(RUNTIME_IDLE_TICK).await;
    }
    panic!("the queue never settled to {what}, last saw {last:?}");
}

async fn two_of_three_started_on_a_queue_of_two() -> (Rig, EventSubscription, QueueId, [Action; 3])
{
    let queue_id = QueueId::new();
    let actions = [
        single(queue_id, SLOW_KIND_ID),
        single(queue_id, SLOW_KIND_ID),
        single(queue_id, SLOW_KIND_ID),
    ];
    let rig = rig(
        vec![queue(queue_id, 2)],
        &[&actions[0], &actions[1], &actions[2]],
    )
    .await;
    let mut sub = rig.bus.subscribe();
    for action in &actions {
        rig.sched.dispatch(req(action)).unwrap();
    }
    let seen = events_until(&mut sub, nth_start(2)).await;
    assert_eq!(
        ids_of(&seen, "action.start"),
        vec![actions[0].id.to_string(), actions[1].id.to_string()],
        "a queue of two must start its first two tasks together"
    );
    (rig, sub, queue_id, actions)
}

async fn quick(engine: &ActionEngineHandle, kind_id: &str) -> PendingQuickAction {
    engine
        .execute_quick_action(
            step(kind_id, SubActionConfig::new()),
            forge_engine::QuickActionOrigin {
                builtin_id: "obs".to_owned(),
                label: kind_id.to_owned(),
            },
            None,
        )
        .await
        .expect("the engine accepts the quick action")
}

fn reason_of(ev: &Event) -> Option<&str> {
    ev.payload.get("reason").and_then(|v| v.as_str())
}

fn queue_of(ev: &Event) -> Option<&str> {
    ev.payload.get("queue_id").and_then(|v| v.as_str())
}

async fn refused_run(
    rig: &mut Rig,
    action: &Action,
    sub: &mut EventSubscription,
) -> (Event, ExecutionContext) {
    rig.sched.dispatch(req(action)).unwrap();
    let skipped = events_until(sub, |ev| ev.kind == "action.skipped")
        .await
        .pop()
        .unwrap();
    (skipped, rig.next_saved().await)
}

fn failure_code(saved: &ExecutionContext) -> String {
    match &saved.outcome {
        ExecutionOutcome::Failed(reason) => reason.code_or_text(),
        other => panic!("a refused run is saved as failed, got {other:?}"),
    }
}

fn concurrent(action: Action) -> Action {
    Action {
        concurrent: true,
        ..action
    }
}

fn admitted(action: &Action) -> SchedulerRequest {
    SchedulerRequest {
        admission: QueueAdmission::from(action),
        ..req(action)
    }
}

fn step_trace(events: &[Event]) -> Vec<(&str, i64)> {
    events
        .iter()
        .filter(|ev| ev.kind == "subaction.run" || ev.kind == "subaction.done")
        .filter_map(|ev| Some((ev.kind.as_str(), ev.payload.get("step_index")?.as_i64()?)))
        .collect()
}

const STOP_GRACE: Duration = Duration::from_secs(1);
const RUN_END_DEADLINE: Duration = Duration::from_secs(600);

async fn end_of(watched: WatchedRun) -> RunEnd {
    tokio::time::timeout(RUN_END_DEADLINE, watched.completion.finished())
        .await
        .expect("a watched run must report how it ended")
}

async fn saved_run_of(rig: &mut Rig, trigger: EventId) -> ExecutionContext {
    tokio::time::timeout(RUN_END_DEADLINE, async {
        loop {
            let saved = rig.saved.recv().await.expect("history channel closed");
            if matches!(saved.metadata, ExecutionMetadata::Trigger { event_id, .. } if event_id == trigger)
            {
                return saved;
            }
        }
    })
    .await
    .expect("the run was never saved to history")
}

#[derive(Debug, Clone, Copy)]
enum Unstartable {
    PausedQueue,
    MissingQueue,
    DisabledAction,
    MissingAction,
    Overflow,
    ClearedWhilePending,
}

async fn watched_unstartable(case: Unstartable) -> RunEnd {
    let queue_id = QueueId::new();
    let target = single(queue_id, INSTANT_KIND_ID);
    let stored = match case {
        Unstartable::DisabledAction => vec![Action {
            enabled: false,
            ..target.clone()
        }],
        Unstartable::MissingAction => Vec::new(),
        _ => vec![target.clone()],
    };
    let rig = rig(vec![queue(queue_id, 1)], &stored.iter().collect::<Vec<_>>()).await;
    let mut request = req(&target);
    match case {
        Unstartable::PausedQueue => {
            rig.sched
                .set_mode(queue_id, QueueMode::PAUSED)
                .await
                .unwrap();
        }
        Unstartable::MissingQueue => request.queue_id = QueueId::new(),
        Unstartable::Overflow => {
            rig.sched
                .set_mode(queue_id, QueueMode::HOLDING)
                .await
                .unwrap();
            for _ in 0..MAX_PENDING_PER_QUEUE {
                rig.sched.dispatch(req(&target)).unwrap();
            }
        }
        Unstartable::ClearedWhilePending => {
            rig.sched
                .set_mode(queue_id, QueueMode::HOLDING)
                .await
                .unwrap();
        }
        Unstartable::DisabledAction | Unstartable::MissingAction => {}
    }
    let watched = rig.sched.dispatch_watched(request).unwrap();
    if matches!(case, Unstartable::ClearedWhilePending) {
        settle(&rig.sched, queue_id, "the watched run held", |s| {
            s.pending == 1
        })
        .await;
        rig.sched
            .clear(queue_id, forge_engine::ClearMode::KeepCurrent)
            .await
            .unwrap();
    }
    let end = end_of(watched).await;
    rig.sched.shutdown();
    end
}

mod queue {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn long_run_does_not_delay_other_queue() {
        let (qa, qb) = (QueueId::new(), QueueId::new());
        let slow = single(qa, SLOW_KIND_ID);
        let quick = single(qb, INSTANT_KIND_ID);
        let rig = rig(vec![queue(qa, 1), queue(qb, 1)], &[&slow, &quick]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(req(&slow)).unwrap();
        events_until(&mut sub, start_of(&slow)).await;
        rig.sched.dispatch(req(&quick)).unwrap();

        let seen = events_until(&mut sub, done_of(&quick)).await;
        assert!(
            !ids_of(&seen, "action.done").contains(&slow.id.to_string()),
            "the other queue's action must finish while the long one is still running"
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn limit_two_runs_two_executions_at_once() {
        let (rig, _sub, queue_id, _) = two_of_three_started_on_a_queue_of_two().await;

        assert_eq!(
            state_of(&rig.sched, queue_id).await.in_flight,
            2,
            "both started executions must hold a slot while they run"
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn limit_two_starts_no_third_while_two_run() {
        let (rig, mut sub, queue_id, _) = two_of_three_started_on_a_queue_of_two().await;

        quiesce().await;

        assert!(
            ids_of(&drain(&mut sub), "action.start").is_empty(),
            "no third execution may start while both slots are taken"
        );
        assert_eq!(state_of(&rig.sched, queue_id).await.pending, 1);
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn slot_stays_taken_until_execution_ends() {
        let queue_id = QueueId::new();
        let slow = single(queue_id, SLOW_KIND_ID);
        let rig = rig(vec![queue(queue_id, 1)], &[&slow]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(req(&slow)).unwrap();
        events_until(&mut sub, start_of(&slow)).await;
        quiesce().await;
        assert_eq!(
            state_of(&rig.sched, queue_id).await.in_flight,
            1,
            "the slot must not be released while the execution is still running"
        );

        rig.open_slow_gate();
        settle(
            &rig.sched,
            queue_id,
            "the slot released after the run",
            |s| s.in_flight == 0,
        )
        .await;
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn next_run_starts_after_runner_panics() {
        let queue_id = QueueId::new();
        let panics = single(queue_id, PANIC_KIND_ID);
        let next = single(queue_id, INSTANT_KIND_ID);
        let rig = rig(vec![queue(queue_id, 1)], &[&panics, &next]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(req(&panics)).unwrap();
        rig.sched.dispatch(req(&next)).unwrap();

        let seen = events_until(&mut sub, done_of(&next)).await;
        assert!(
            ids_of(&seen, "action.start").contains(&panics.id.to_string()),
            "the panicking action must have started before the next one ran"
        );
        rig.sched.shutdown();
    }
}

mod shutdown {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn records_waiting_run_as_cancelled_without_next_step() {
        let queue_id = QueueId::new();
        let waiting = long_wait_then_instant(queue_id);
        let mut rig = rig(vec![queue(queue_id, 1)], &[&waiting]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(req(&waiting)).unwrap();
        events_until(&mut sub, start_of(&waiting)).await;
        let stopped_at = tokio::time::Instant::now();
        rig.engine.clone().shutdown();

        let saved = rig.next_saved().await;
        assert_eq!(saved.outcome, ExecutionOutcome::Cancelled);
        assert_eq!(
            saved.telemetry.len(),
            1,
            "the step after the cancelled wait must never run"
        );
        assert!(
            stopped_at.elapsed() < Duration::from_secs(1),
            "the cancelled run must end long before its 60 s wait, took {:?}",
            stopped_at.elapsed()
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn releases_slot_of_cancelled_run() {
        let queue_id = QueueId::new();
        let waiting = long_wait_then_instant(queue_id);
        let mut rig = rig(vec![queue(queue_id, 1)], &[&waiting]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(req(&waiting)).unwrap();
        events_until(&mut sub, start_of(&waiting)).await;
        rig.engine.clone().shutdown();
        rig.next_saved().await;

        settle(
            &rig.sched,
            queue_id,
            "the cancelled run's slot released",
            |s| s.in_flight == 0,
        )
        .await;
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn quick_action_in_intake_reports_no_outcome() {
        let rig = rig(Vec::new(), &[]).await;

        rig.engine.clone().shutdown();
        let pending = quick(&rig.engine, INSTANT_KIND_ID).await;

        assert!(matches!(
            pending.outcome().await,
            Err(EngineError::EngineNoOutcome)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn cancels_running_quick_action() {
        let rig = rig(Vec::new(), &[]).await;
        let pending = quick(&rig.engine, UNTIL_CANCELLED_KIND_ID).await;
        rig.until_cancelled_running.notified().await;

        rig.engine.clone().shutdown();

        let outcome = tokio::time::timeout(QUIET_STEP, pending.outcome())
            .await
            .expect("the running quick action never saw the shutdown")
            .expect("a step that ran reports its outcome");
        assert!(
            matches!(&outcome, SubActionOutcome::Failed(reason) if reason.code_or_text() == CANCELLED_REASON),
            "{outcome:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn queued_run_skips_as_engine_stopped_freeing_slot() {
        let queue_id = QueueId::new();
        let action = single(queue_id, INSTANT_KIND_ID);
        let rig = rig(vec![queue(queue_id, 1)], &[&action]).await;
        let mut sub = rig.bus.subscribe();
        rig.engine.clone().shutdown();
        while rig
            .engine
            .dispatch(ExecutionRequest {
                action_id: action.id,
                trigger_event_id: EventId::new(),
                trigger_kind: None,
                manual_test: false,
                initial_args: ArgStack::new(),
            })
            .await
            .is_ok()
        {
            tokio::task::yield_now().await;
        }

        rig.sched.dispatch(req(&action)).unwrap();

        let skipped = events_until(&mut sub, |ev| ev.kind == "action.skipped")
            .await
            .pop()
            .unwrap();
        assert_eq!(reason_of(&skipped), Some(RunRefusal::EngineStopped.code()));
        settle(
            &rig.sched,
            queue_id,
            "the undelivered run's slot released",
            |s| s.in_flight == 0,
        )
        .await;
        rig.sched.shutdown();
    }
}

mod quick_action {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn long_one_does_not_block_next() {
        let mut rig = rig(Vec::new(), &[]).await;

        rig.engine
            .execute_quick_action(
                step(SLOW_KIND_ID, SubActionConfig::new()),
                forge_engine::QuickActionOrigin {
                    builtin_id: "obs".to_owned(),
                    label: "slow".to_owned(),
                },
                None,
            )
            .await
            .unwrap();
        rig.engine
            .execute_quick_action(
                step(INSTANT_KIND_ID, SubActionConfig::new()),
                forge_engine::QuickActionOrigin {
                    builtin_id: "obs".to_owned(),
                    label: "instant".to_owned(),
                },
                None,
            )
            .await
            .unwrap();

        let saved = rig.next_saved().await;
        assert!(
            matches!(&saved.metadata, ExecutionMetadata::QuickAction { label, .. } if label == "instant"),
            "the instant quick action must finish while the slow one runs, got {:?}",
            saved.metadata
        );
    }

    fn succeeded(outcome: &SubActionOutcome) -> bool {
        matches!(outcome, SubActionOutcome::Success)
    }

    fn failed_with_runner_reason(outcome: &SubActionOutcome) -> bool {
        matches!(outcome, SubActionOutcome::Failed(reason) if reason.code_or_text() == FAILURE_REASON)
    }

    fn skipped(outcome: &SubActionOutcome) -> bool {
        matches!(outcome, SubActionOutcome::Skipped(_))
    }

    #[rstest]
    #[case::success(INSTANT_KIND_ID, succeeded)]
    #[case::failure(FAILING_KIND_ID, failed_with_runner_reason)]
    #[case::unregistered_step(UNREGISTERED_KIND_ID, skipped)]
    #[tokio::test(start_paused = true)]
    async fn reports_how_its_step_ended(
        #[case] kind_id: &str,
        #[case] expected: fn(&SubActionOutcome) -> bool,
    ) {
        let rig = rig(Vec::new(), &[]).await;

        let outcome = quick(&rig.engine, kind_id)
            .await
            .outcome()
            .await
            .expect("a running engine reports every quick action's outcome");

        assert!(expected(&outcome), "{outcome:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn unawaited_outcome_still_saves_run() {
        let mut rig = rig(Vec::new(), &[]).await;

        drop(quick(&rig.engine, INSTANT_KIND_ID).await);

        let saved = rig.next_saved().await;
        assert!(
            matches!(&saved.metadata, ExecutionMetadata::QuickAction { label, .. } if label == INSTANT_KIND_ID),
            "the abandoned quick action must still record its run, got {:?}",
            saved.metadata
        );
    }

    #[tokio::test(start_paused = true)]
    async fn reports_outcome_before_run_is_saved() {
        let mut rig = rig(Vec::new(), &[]).await;
        rig.save_gate.send_replace(false);

        let outcome = tokio::time::timeout(
            QUIET_STEP,
            quick(&rig.engine, INSTANT_KIND_ID).await.outcome(),
        )
        .await;
        assert!(
            matches!(outcome, Ok(Ok(SubActionOutcome::Success))),
            "a slow history write must not hold back the caller's outcome"
        );

        rig.save_gate.send_replace(true);
        let saved = tokio::time::timeout(Duration::from_secs(5), rig.saved.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            saved.metadata,
            ExecutionMetadata::QuickAction { .. }
        ));
    }
}

mod history {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn run_finishing_last_keeps_earlier_start_time() {
        let queue_id = QueueId::new();
        let first = single(queue_id, SLOW_KIND_ID);
        let second = single(queue_id, INSTANT_KIND_ID);
        let mut rig = rig(vec![queue(queue_id, 2)], &[&first, &second]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(req(&first)).unwrap();
        events_until(&mut sub, start_of(&first)).await;
        rig.sched.dispatch(req(&second)).unwrap();
        let finished_first = rig.next_saved().await;
        rig.open_slow_gate();
        let finished_last = rig.next_saved().await;

        assert_eq!(
            (finished_first.action_id, finished_last.action_id),
            (second.id, first.id),
            "the later-started run must be saved first for this scenario to hold"
        );
        assert!(
            finished_last.started_at < finished_first.started_at,
            "a run's start time must be taken when it starts, not when it is saved"
        );
        rig.sched.shutdown();
    }
}

mod refused_run {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn disabled_action_is_saved_as_failed_on_its_own_queue() {
        let queue_id = QueueId::new();
        let disabled = Action {
            enabled: false,
            ..single(queue_id, INSTANT_KIND_ID)
        };
        let mut rig = rig(vec![queue(queue_id, 1)], &[&disabled]).await;
        let mut sub = rig.bus.subscribe();

        let (skipped, saved) = refused_run(&mut rig, &disabled, &mut sub).await;

        assert_eq!(reason_of(&skipped), Some(RunRefusal::ActionDisabled.code()));
        assert_eq!(queue_of(&skipped), Some(queue_id.to_string().as_str()));
        assert_eq!(failure_code(&saved), "core.action_disabled");
        assert!(saved.telemetry.is_empty(), "no step of a refused run runs");
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn deleted_action_is_saved_as_failed_on_default_queue() {
        let queue_id = QueueId::new();
        let deleted = single(queue_id, INSTANT_KIND_ID);
        let mut rig = rig(vec![queue(queue_id, 1)], &[]).await;
        let mut sub = rig.bus.subscribe();

        let (skipped, saved) = refused_run(&mut rig, &deleted, &mut sub).await;

        assert_eq!(reason_of(&skipped), Some(RunRefusal::ActionNotFound.code()));
        assert_eq!(
            queue_of(&skipped),
            Some(DEFAULT_QUEUE_ID.to_string().as_str())
        );
        assert_eq!(failure_code(&saved), "core.unknown_action");
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn unreadable_actions_save_storage_failure() {
        let queue_id = QueueId::new();
        let wanted = single(queue_id, INSTANT_KIND_ID);
        let mut rig = rig(vec![queue(queue_id, 1)], &[&wanted]).await;
        rig.repo.set_list_unreadable(true);
        let mut sub = rig.bus.subscribe();

        let (skipped, saved) = refused_run(&mut rig, &wanted, &mut sub).await;

        assert_eq!(
            reason_of(&skipped),
            Some(RunRefusal::ActionsUnavailable.code())
        );
        assert_eq!(failure_code(&saved), "core.storage_failed");
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn failed_lookup_outside_catalog_saves_storage_failure() {
        let queue_id = QueueId::new();
        let disabled = Action {
            enabled: false,
            ..single(queue_id, INSTANT_KIND_ID)
        };
        let mut rig = rig(vec![queue(queue_id, 1)], &[&disabled]).await;
        rig.repo.set_get_unreadable(true);
        let mut sub = rig.bus.subscribe();

        let (skipped, saved) = refused_run(&mut rig, &disabled, &mut sub).await;

        assert_eq!(
            reason_of(&skipped),
            Some(RunRefusal::ActionsUnavailable.code())
        );
        assert_eq!(failure_code(&saved), "core.storage_failed");
        rig.sched.shutdown();
    }
}

mod alongside {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn starts_while_only_slot_is_busy() {
        let queue_id = QueueId::new();
        let slow = single(queue_id, SLOW_KIND_ID);
        let beside = concurrent(single(queue_id, INSTANT_KIND_ID));
        let rig = rig(vec![queue(queue_id, 1)], &[&slow, &beside]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(req(&slow)).unwrap();
        events_until(&mut sub, start_of(&slow)).await;
        rig.sched.dispatch(admitted(&beside)).unwrap();

        let seen = events_until(&mut sub, done_of(&beside)).await;
        assert!(
            !ids_of(&seen, "action.done").contains(&slow.id.to_string()),
            "the concurrent action must finish while the slow one still holds the only slot"
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn counts_in_flight_beyond_queue_limit() {
        let queue_id = QueueId::new();
        let slow = single(queue_id, SLOW_KIND_ID);
        let beside = concurrent(single(queue_id, SLOW_KIND_ID));
        let rig = rig(vec![queue(queue_id, 1)], &[&slow, &beside]).await;

        rig.sched.dispatch(req(&slow)).unwrap();
        rig.sched.dispatch(admitted(&beside)).unwrap();

        settle(
            &rig.sched,
            queue_id,
            "both runs in flight on a queue of one",
            |s| s.in_flight == 2 && s.pending == 0,
        )
        .await;
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn leaves_slot_to_gated_run() {
        let queue_id = QueueId::new();
        let beside = concurrent(single(queue_id, SLOW_KIND_ID));
        let gated = single(queue_id, INSTANT_KIND_ID);
        let rig = rig(vec![queue(queue_id, 1)], &[&beside, &gated]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(admitted(&beside)).unwrap();
        events_until(&mut sub, start_of(&beside)).await;
        rig.sched.dispatch(req(&gated)).unwrap();

        let seen = events_until(&mut sub, done_of(&gated)).await;
        assert!(
            !ids_of(&seen, "action.done").contains(&beside.id.to_string()),
            "the gated action must take the slot while the concurrent one still runs"
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn runs_its_steps_in_order() {
        let queue_id = QueueId::new();
        let both = concurrent(action(
            queue_id,
            vec![
                step(SLOW_KIND_ID, SubActionConfig::new()),
                step(INSTANT_KIND_ID, SubActionConfig::new()),
            ],
        ));
        let rig = rig(vec![queue(queue_id, 1)], &[&both]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(admitted(&both)).unwrap();
        let mut seen = events_until(&mut sub, start_of(&both)).await;
        quiesce().await;
        seen.extend(drain(&mut sub));
        rig.open_slow_gate();
        seen.extend(events_until(&mut sub, done_of(&both)).await);

        assert_eq!(
            step_trace(&seen),
            vec![
                ("subaction.run", 0),
                ("subaction.done", 0),
                ("subaction.run", 1),
                ("subaction.done", 1),
            ]
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn held_queue_withholds_it_until_resume() {
        let queue_id = QueueId::new();
        let beside = concurrent(single(queue_id, INSTANT_KIND_ID));
        let rig = rig(vec![queue(queue_id, 1)], &[&beside]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched
            .set_mode(queue_id, QueueMode::HOLDING)
            .await
            .unwrap();
        rig.sched.dispatch(admitted(&beside)).unwrap();
        settle(&rig.sched, queue_id, "the run held", |s| s.pending == 1).await;
        quiesce().await;
        let while_held = drain(&mut sub);
        rig.sched
            .set_mode(queue_id, QueueMode::RUNNING)
            .await
            .unwrap();
        let after_resume = events_until(&mut sub, done_of(&beside)).await;

        assert_eq!(
            (
                ids_of(&while_held, "action.start"),
                ids_of(&after_resume, "action.start")
            ),
            (Vec::new(), vec![beside.id.to_string()])
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn bypass_pause_passes_held_queue() {
        let queue_id = QueueId::new();
        let plain = concurrent(single(queue_id, INSTANT_KIND_ID));
        let bypass = Action {
            bypass_pause: true,
            ..concurrent(single(queue_id, INSTANT_KIND_ID))
        };
        let rig = rig(vec![queue(queue_id, 1)], &[&plain, &bypass]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched
            .set_mode(queue_id, QueueMode::HOLDING)
            .await
            .unwrap();
        rig.sched.dispatch(admitted(&plain)).unwrap();
        rig.sched.dispatch(admitted(&bypass)).unwrap();
        let seen = events_until(&mut sub, done_of(&bypass)).await;

        assert_eq!(
            (
                ids_of(&seen, "action.start"),
                state_of(&rig.sched, queue_id).await.pending
            ),
            (vec![bypass.id.to_string()], 1)
        );
        rig.sched.shutdown();
    }

    #[rstest]
    #[case::paused(QueueMode::PAUSED, RunRefusal::QueuePaused)]
    #[case::draining(QueueMode::DRAINING, RunRefusal::QueueDraining)]
    #[tokio::test(start_paused = true)]
    async fn refused_by_queue_mode(#[case] mode: QueueMode, #[case] refusal: RunRefusal) {
        let queue_id = QueueId::new();
        let beside = concurrent(single(queue_id, INSTANT_KIND_ID));
        let rig = rig(vec![queue(queue_id, 1)], &[&beside]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.set_mode(queue_id, mode).await.unwrap();
        rig.sched.dispatch(admitted(&beside)).unwrap();
        let seen = events_until(&mut sub, |ev| ev.kind == "action.skipped").await;

        assert_eq!(seen.last().and_then(reason_of), Some(refusal.code()));
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn past_pending_cap_counts_as_overflow() {
        let queue_id = QueueId::new();
        let plain = single(queue_id, INSTANT_KIND_ID);
        let beside = concurrent(single(queue_id, INSTANT_KIND_ID));
        let rig = rig(vec![queue(queue_id, 1)], &[&plain, &beside]).await;

        rig.sched
            .set_mode(queue_id, QueueMode::HOLDING)
            .await
            .unwrap();
        for _ in 0..MAX_PENDING_PER_QUEUE {
            rig.sched.dispatch(req(&plain)).unwrap();
        }
        rig.sched.dispatch(admitted(&beside)).unwrap();

        settle(
            &rig.sched,
            queue_id,
            "the alongside run counted as overflow",
            |s| s.pending == MAX_PENDING_PER_QUEUE && s.overflowed == 1,
        )
        .await;
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn clear_discards_withheld_runs() {
        let queue_id = QueueId::new();
        let beside = concurrent(single(queue_id, INSTANT_KIND_ID));
        let rig = rig(vec![queue(queue_id, 1)], &[&beside]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched
            .set_mode(queue_id, QueueMode::HOLDING)
            .await
            .unwrap();
        for _ in 0..2 {
            rig.sched.dispatch(admitted(&beside)).unwrap();
        }
        settle(&rig.sched, queue_id, "two runs held", |s| s.pending == 2).await;
        rig.sched
            .clear(queue_id, forge_engine::ClearMode::KeepCurrent)
            .await
            .unwrap();
        rig.sched
            .set_mode(queue_id, QueueMode::RUNNING)
            .await
            .unwrap();
        quiesce().await;

        assert!(
            ids_of(&drain(&mut sub), "action.start").is_empty(),
            "cleared alongside runs must never start"
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn clear_cancelling_current_cancels_running_one() {
        let queue_id = QueueId::new();
        let waiting = concurrent(long_wait_then_instant(queue_id));
        let mut rig = rig(vec![queue(queue_id, 1)], &[&waiting]).await;
        let mut sub = rig.bus.subscribe();

        rig.sched.dispatch(admitted(&waiting)).unwrap();
        events_until(&mut sub, start_of(&waiting)).await;
        rig.sched
            .clear(queue_id, forge_engine::ClearMode::CancelCurrent)
            .await
            .unwrap();

        assert_eq!(rig.next_saved().await.outcome, ExecutionOutcome::Cancelled);
        rig.sched.shutdown();
    }
}

mod stop {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn drains_after_running_action_ends() {
        let queue_id = QueueId::new();
        let waiting = long_wait_then_instant(queue_id);
        let mut rig = rig(vec![queue(queue_id, 1)], &[&waiting]).await;
        let mut sub = rig.bus.subscribe();
        rig.sched.dispatch(req(&waiting)).unwrap();
        events_until(&mut sub, start_of(&waiting)).await;

        rig.sched.shutdown();
        rig.engine.shutdown();
        let (queues, engine) = tokio::join!(
            rig.sched.stopped(STOP_GRACE),
            rig.engine.stopped(STOP_GRACE)
        );

        assert_eq!(
            (queues, engine),
            (TaskShutdown::Drained, TaskShutdown::Drained)
        );
        assert_eq!(rig.next_saved().await.outcome, ExecutionOutcome::Cancelled);
    }

    #[tokio::test(start_paused = true)]
    async fn drains_idle_engine_with_every_queue_worker() {
        let queue_id = QueueId::new();
        let rig = rig(vec![queue(queue_id, 1), queue(QueueId::new(), 2)], &[]).await;

        let (queues, engine) = tokio::join!(
            rig.sched.stopped(STOP_GRACE),
            rig.engine.stopped(STOP_GRACE)
        );

        assert_eq!(
            (queues, engine),
            (TaskShutdown::Drained, TaskShutdown::Drained)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ends_running_quick_action_before_returning() {
        let rig = rig(Vec::new(), &[]).await;
        let pending = quick(&rig.engine, UNTIL_CANCELLED_KIND_ID).await;
        rig.until_cancelled_running.notified().await;

        let stopped = rig.engine.stopped(STOP_GRACE).await;

        assert_eq!(stopped, TaskShutdown::Drained);
        assert!(pending.outcome().await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn aborts_run_ignoring_cancel_once_grace_runs_out() {
        let queue_id = QueueId::new();
        let stuck = single(queue_id, SLOW_KIND_ID);
        let rig = rig(vec![queue(queue_id, 1)], &[&stuck]).await;
        let mut sub = rig.bus.subscribe();
        rig.sched.dispatch(req(&stuck)).unwrap();
        events_until(&mut sub, start_of(&stuck)).await;
        let asked = tokio::time::Instant::now();

        let (queues, engine) = tokio::join!(
            rig.sched.stopped(STOP_GRACE),
            rig.engine.stopped(STOP_GRACE)
        );

        assert_eq!(asked.elapsed(), STOP_GRACE);
        assert!(matches!(queues, TaskShutdown::Aborted { .. }), "{queues:?}");
        assert!(matches!(engine, TaskShutdown::Aborted { .. }), "{engine:?}");
    }
}

mod watched_run {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn cancel_ends_only_that_run() {
        let queue_id = QueueId::new();
        let waiting = long_wait_then_instant(queue_id);
        let mut rig = rig(vec![queue(queue_id, 2)], &[&waiting]).await;
        let mut sub = rig.bus.subscribe();
        let (watched_req, plain_req) = (req(&waiting), req(&waiting));
        let plain_trigger = plain_req.trigger_event_id;

        let watched = rig.sched.dispatch_watched(watched_req).unwrap();
        rig.sched.dispatch(plain_req).unwrap();
        events_until(&mut sub, nth_start(2)).await;
        watched.canceller.cancel();

        assert_eq!(
            end_of(watched).await,
            RunEnd::Finished(ExecutionOutcome::Cancelled)
        );
        assert_eq!(
            saved_run_of(&mut rig, plain_trigger).await.outcome,
            ExecutionOutcome::Success,
            "the unwatched run of the same action must run to the end"
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn cancelled_one_is_saved_as_cancelled() {
        let queue_id = QueueId::new();
        let waiting = long_wait_then_instant(queue_id);
        let mut rig = rig(vec![queue(queue_id, 1)], &[&waiting]).await;
        let mut sub = rig.bus.subscribe();
        let request = req(&waiting);
        let trigger = request.trigger_event_id;

        let watched = rig.sched.dispatch_watched(request).unwrap();
        events_until(&mut sub, start_of(&waiting)).await;
        watched.canceller.cancel();

        let saved = saved_run_of(&mut rig, trigger).await;
        assert_eq!(saved.outcome, ExecutionOutcome::Cancelled);
        assert_eq!(
            saved.telemetry.len(),
            1,
            "the step after the cancelled wait must never run"
        );
        rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn cancelled_while_pending_runs_no_step() {
        let queue_id = QueueId::new();
        let holder = single(queue_id, SLOW_KIND_ID);
        let behind = single(queue_id, INSTANT_KIND_ID);
        let mut rig = rig(vec![queue(queue_id, 1)], &[&holder, &behind]).await;
        let mut sub = rig.bus.subscribe();
        let request = req(&behind);
        let trigger = request.trigger_event_id;

        rig.sched.dispatch(req(&holder)).unwrap();
        events_until(&mut sub, start_of(&holder)).await;
        let watched = rig.sched.dispatch_watched(request).unwrap();
        settle(&rig.sched, queue_id, "the watched run pending", |s| {
            s.pending == 1
        })
        .await;
        watched.canceller.cancel();
        rig.open_slow_gate();

        assert_eq!(
            end_of(watched).await,
            RunEnd::Finished(ExecutionOutcome::Cancelled)
        );
        assert!(
            saved_run_of(&mut rig, trigger).await.telemetry.is_empty(),
            "no step of a run cancelled before it started may run"
        );
        rig.sched.shutdown();
    }

    #[rstest::rstest]
    #[case::paused_queue(Unstartable::PausedQueue)]
    #[case::missing_queue(Unstartable::MissingQueue)]
    #[case::disabled_action(Unstartable::DisabledAction)]
    #[case::missing_action(Unstartable::MissingAction)]
    #[case::overflow(Unstartable::Overflow)]
    #[case::cleared_while_pending(Unstartable::ClearedWhilePending)]
    #[tokio::test(start_paused = true)]
    async fn reports_not_started_when_unstartable(#[case] case: Unstartable) {
        assert_eq!(watched_unstartable(case).await, RunEnd::NotStarted);
    }

    fn finished_successfully(end: &RunEnd) -> bool {
        *end == RunEnd::Finished(ExecutionOutcome::Success)
    }

    fn finished_failed(end: &RunEnd) -> bool {
        matches!(end, RunEnd::Finished(ExecutionOutcome::Failed(_)))
    }

    #[rstest]
    #[case::success(INSTANT_KIND_ID, finished_successfully)]
    #[case::failure(FAILING_KIND_ID, finished_failed)]
    #[tokio::test(start_paused = true)]
    async fn reports_outcome_its_steps_reached(
        #[case] kind_id: &str,
        #[case] expected: fn(&RunEnd) -> bool,
    ) {
        let queue_id = QueueId::new();
        let watched = single(queue_id, kind_id);
        let rig = rig(vec![queue(queue_id, 1)], &[&watched]).await;

        let end = end_of(rig.sched.dispatch_watched(req(&watched)).unwrap()).await;

        assert!(expected(&end), "{end:?}");
        rig.sched.shutdown();
    }

    struct StartedWatched {
        rig: Rig,
        queue_id: QueueId,
        action: Action,
        watched: WatchedRun,
    }

    async fn started_watched_wait() -> StartedWatched {
        let queue_id = QueueId::new();
        let action = long_wait_then_instant(queue_id);
        let rig = rig(vec![queue(queue_id, 1)], &[&action]).await;
        let mut sub = rig.bus.subscribe();
        let watched = rig.sched.dispatch_watched(req(&action)).unwrap();
        events_until(&mut sub, start_of(&action)).await;
        StartedWatched {
            rig,
            queue_id,
            action,
            watched,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn reports_cancelled_when_action_is_cancelled() {
        let started = started_watched_wait().await;

        started.rig.cancel_registry.cancel(started.action.id);

        assert_eq!(
            end_of(started.watched).await,
            RunEnd::Finished(ExecutionOutcome::Cancelled)
        );
        started.rig.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn reports_cancelled_when_queue_clear_cancels_current() {
        let started = started_watched_wait().await;

        started
            .rig
            .sched
            .clear(started.queue_id, forge_engine::ClearMode::CancelCurrent)
            .await
            .unwrap();

        assert_eq!(
            end_of(started.watched).await,
            RunEnd::Finished(ExecutionOutcome::Cancelled)
        );
        started.rig.sched.shutdown();
    }
}
