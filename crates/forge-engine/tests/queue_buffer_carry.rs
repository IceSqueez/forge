#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use forge_storage::test_support::MemoryActions;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{
    ActionCancelRegistry, Catalog, MAX_PENDING_PER_QUEUE, QueueAdmission, QueueMode,
    QueueRuntimeState, QueueScheduler, QueueSchedulerHandle, SchedulerRequest, spawn_action_engine,
};
use forge_events::Event;
use forge_events::EventSubscription;
use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRegistry, SubActionRunner,
};
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::{ActionRepo, ActionStats, CatalogRevision, HistoryRepo, StorageError};
use forge_types::{
    Action, ActionId, ArgStack, EventId, ExecutionContext, Queue, QueueId, SubActionConfig,
    SubActionStep, SubActionTelemetry,
};
use time::OffsetDateTime;
use tokio::sync::watch;

const GATE_KIND_ID: &str = "test.gate";
const SETTLE_ROUNDS: usize = 200;
const RUNTIME_IDLE_TICK: Duration = Duration::from_millis(1);
const QUIET_STEP: Duration = Duration::from_secs(5);
const QUIET_ROUNDS: usize = 4;

struct NullHistoryRepo;

#[async_trait]
impl HistoryRepo for NullHistoryRepo {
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
        _contexts: &[forge_types::ExecutionContext],
    ) -> Result<(), forge_storage::StorageError> {
        Ok(())
    }

    async fn recent(
        &self,
        _limit: u32,
    ) -> Result<Vec<forge_types::ExecutionContext>, forge_storage::StorageError> {
        Ok(Vec::new())
    }
}

struct Gate {
    open: watch::Sender<bool>,
}

impl Gate {
    fn shut() -> (Self, watch::Receiver<bool>) {
        let (tx, rx) = watch::channel(false);
        (Self { open: tx }, rx)
    }

    fn open(&self) {
        self.open.send_replace(true);
    }
}

struct GateRunner {
    open: watch::Receiver<bool>,
}

impl StepCatalogEntry for GateRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Delay
    }
    fn label(&self) -> &str {
        "Gate"
    }
    fn summary(&self) -> &str {
        "Blocks the execution until the test opens the gate"
    }
    fn search_text(&self) -> &str {
        "gate"
    }
    fn icon_name(&self) -> &str {
        "clock-pause"
    }
}

#[async_trait]
impl SubActionRunner for GateRunner {
    fn id(&self) -> &str {
        GATE_KIND_ID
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
        let timer = StepTimer::start(ctx, GATE_KIND_ID);
        let mut open = self.open.clone();
        while !*open.borrow_and_update() {
            if open.changed().await.is_err() {
                break;
            }
        }
        (timer.success(), None)
    }
}

struct GatedQueue {
    bus: Arc<EventBus>,
    sched: QueueSchedulerHandle,
    gate: Gate,
    q_id: QueueId,
}

fn queue_with(id: QueueId, concurrency: u32) -> Queue {
    Queue {
        id,
        name: "gated".to_string(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::new(concurrency).unwrap(),
    }
}

fn gated_action(id: ActionId, queue_id: QueueId) -> Action {
    forge_test_support::sequential_action(
        id,
        "gated",
        queue_id,
        vec![SubActionStep {
            kind_id: GATE_KIND_ID.to_owned(),
            config: BTreeMap::new(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }],
    )
}

fn req(queue_id: QueueId, action_id: ActionId) -> SchedulerRequest {
    SchedulerRequest {
        queue_id,
        action_id,
        trigger_event_id: EventId::new(),
        trigger_kind: None,
        manual_test: false,
        initial_args: ArgStack::new(),
        admission: QueueAdmission::default(),
    }
}

async fn gated_queue(concurrency: u32, actions: &[ActionId]) -> GatedQueue {
    let q_id = QueueId::new();
    let repo = MemoryActions::default();
    for id in actions {
        repo.save(&gated_action(*id, q_id)).await.unwrap();
    }

    let (gate, open) = Gate::shut();
    let mut registry = SubActionRegistry::new();
    registry.register(Box::new(GateRunner { open })).unwrap();

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let repo: Arc<dyn ActionRepo> = Arc::new(repo);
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
        history: Arc::new(NullHistoryRepo),
        sub_action_registry: Arc::new(registry),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    let sched = QueueScheduler::spawn(
        engine,
        Arc::clone(&bus),
        vec![queue_with(q_id, concurrency)],
    );
    GatedQueue {
        bus,
        sched,
        gate,
        q_id,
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

fn start_of(action_id: ActionId) -> impl FnMut(&Event) -> bool {
    let target = action_id.to_string();
    move |ev| ev.kind == "action.start" && action_id_of(ev).as_deref() == Some(target.as_str())
}

fn done_of(action_id: ActionId) -> impl FnMut(&Event) -> bool {
    let target = action_id.to_string();
    move |ev| ev.kind == "action.done" && action_id_of(ev).as_deref() == Some(target.as_str())
}

async fn settle(
    sched: &QueueSchedulerHandle,
    q_id: QueueId,
    what: &str,
    want: impl Fn(&QueueRuntimeState) -> bool,
) -> QueueRuntimeState {
    let mut last = None;
    for _ in 0..SETTLE_ROUNDS {
        let state = state_of(sched, q_id).await;
        if want(&state) {
            return state;
        }
        last = Some(state);
        tokio::time::sleep(RUNTIME_IDLE_TICK).await;
    }
    panic!("the queue never settled to {what}, last saw {last:?}");
}

async fn state_of(sched: &QueueSchedulerHandle, q_id: QueueId) -> QueueRuntimeState {
    sched
        .queue_states()
        .await
        .unwrap()
        .remove(&q_id)
        .expect("the queue stays registered")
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

async fn three_running_on_a_queue_of_four(extra: &[ActionId]) -> (GatedQueue, [ActionId; 3]) {
    let running = [ActionId::new(), ActionId::new(), ActionId::new()];
    let actions: Vec<ActionId> = running.iter().chain(extra).copied().collect();
    let q = gated_queue(4, &actions).await;
    for id in running {
        q.sched.dispatch(req(q.q_id, id)).unwrap();
    }
    settle(&q.sched, q.q_id, "three running executions", |s| {
        s.in_flight == 3
    })
    .await;
    (q, running)
}

async fn quiesce() {
    tokio::time::sleep(QUIET_STEP).await;
}

mod concurrency_change {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn carries_held_buffer_in_enqueue_order() {
        let (a, b, c) = (ActionId::new(), ActionId::new(), ActionId::new());
        let q = gated_queue(4, &[a, b, c]).await;
        q.gate.open();
        let mut sub = q.bus.subscribe();

        q.sched.set_mode(q.q_id, QueueMode::HOLDING).await.unwrap();
        for id in [a, b, c] {
            q.sched.dispatch(req(q.q_id, id)).unwrap();
        }
        settle(&q.sched, q.q_id, "three held tasks", |s| s.pending == 3).await;

        q.sched.reconfigure(queue_with(q.q_id, 1)).await.unwrap();

        let changed = state_of(&q.sched, q.q_id).await;
        assert_eq!(
            changed.pending, 3,
            "a concurrency change must keep every held task buffered"
        );
        assert_eq!(
            changed.in_flight, 0,
            "a held queue must run nothing across a concurrency change"
        );

        q.sched.set_mode(q.q_id, QueueMode::RUNNING).await.unwrap();
        let seen = events_until(&mut sub, done_of(c)).await;
        assert_eq!(
            ids_of(&seen, "action.start"),
            vec![a.to_string(), b.to_string(), c.to_string()],
            "the kept buffer must replay in enqueue order"
        );
        q.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_tasks_behind_busy_slots_in_enqueue_order() {
        let (g1, g2, b, c) = (
            ActionId::new(),
            ActionId::new(),
            ActionId::new(),
            ActionId::new(),
        );
        let q = gated_queue(2, &[g1, g2, b, c]).await;
        let mut sub = q.bus.subscribe();

        for id in [g1, g2] {
            q.sched.dispatch(req(q.q_id, id)).unwrap();
        }
        settle(&q.sched, q.q_id, "both permits taken", |s| s.in_flight == 2).await;
        for id in [b, c] {
            q.sched.dispatch(req(q.q_id, id)).unwrap();
        }
        settle(&q.sched, q.q_id, "two tasks behind the busy slots", |s| {
            s.pending == 2
        })
        .await;

        q.sched.reconfigure(queue_with(q.q_id, 1)).await.unwrap();
        q.gate.open();

        let seen = events_until(&mut sub, done_of(c)).await;
        let (b_id, c_id) = (b.to_string(), c.to_string());
        let carried: Vec<String> = ids_of(&seen, "action.start")
            .into_iter()
            .filter(|id| *id == b_id || *id == c_id)
            .collect();
        assert_eq!(
            carried,
            vec![b_id, c_id],
            "tasks waiting for a slot must survive the concurrency change in enqueue order"
        );
        q.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn to_current_value_leaves_slot_untouched() {
        let (running, filler) = (ActionId::new(), ActionId::new());
        let q = gated_queue(1, &[running, filler]).await;
        let mut sub = q.bus.subscribe();

        q.sched.dispatch(req(q.q_id, running)).unwrap();
        events_until(&mut sub, start_of(running)).await;
        q.sched.set_mode(q.q_id, QueueMode::HOLDING).await.unwrap();
        for _ in 0..MAX_PENDING_PER_QUEUE {
            q.sched.dispatch(req(q.q_id, filler)).unwrap();
        }
        q.sched.dispatch(req(q.q_id, filler)).unwrap();

        q.sched.reconfigure(queue_with(q.q_id, 1)).await.unwrap();

        let state = state_of(&q.sched, q.q_id).await;
        assert_eq!(
            state.pending, MAX_PENDING_PER_QUEUE,
            "an unchanged concurrency must not touch the buffer"
        );
        assert_eq!(
            state.overflowed, 1,
            "a clamped no-op must not reset the overflow counter"
        );
        assert_eq!(
            state.mode,
            QueueMode::HOLDING,
            "a clamped no-op must not reset the mode"
        );
        assert_eq!(
            state.in_flight, 1,
            "a clamped no-op must not drop the running execution"
        );
        q.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn queues_later_dispatch_behind_buffered_tasks() {
        let (a, b, d) = (ActionId::new(), ActionId::new(), ActionId::new());
        let q = gated_queue(4, &[a, b, d]).await;
        q.gate.open();
        let mut sub = q.bus.subscribe();

        q.sched.set_mode(q.q_id, QueueMode::HOLDING).await.unwrap();
        for id in [a, b] {
            q.sched.dispatch(req(q.q_id, id)).unwrap();
        }
        settle(&q.sched, q.q_id, "two held tasks", |s| s.pending == 2).await;

        q.sched.reconfigure(queue_with(q.q_id, 1)).await.unwrap();
        q.sched.dispatch(req(q.q_id, d)).unwrap();

        q.sched.set_mode(q.q_id, QueueMode::RUNNING).await.unwrap();
        let seen = events_until(&mut sub, done_of(d)).await;
        assert_eq!(
            ids_of(&seen, "action.start"),
            vec![a.to_string(), b.to_string(), d.to_string()],
            "a dispatch after the change must queue behind everything already buffered"
        );
        q.sched.shutdown();
    }
}

mod clear {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keep_current_leaves_running_execution_cancellable() {
        let (a, d) = (ActionId::new(), ActionId::new());
        let q = gated_queue(1, &[a, d]).await;
        let mut sub = q.bus.subscribe();

        q.sched.dispatch(req(q.q_id, a)).unwrap();
        events_until(&mut sub, start_of(a)).await;

        q.sched
            .clear(q.q_id, forge_engine::ClearMode::KeepCurrent)
            .await
            .unwrap();
        let kept = state_of(&q.sched, q.q_id).await;
        assert_eq!(
            kept.in_flight, 1,
            "keep_current must leave the running execution registered on the slot"
        );

        q.sched
            .clear(q.q_id, forge_engine::ClearMode::CancelCurrent)
            .await
            .unwrap();
        q.gate.open();
        settle(&q.sched, q.q_id, "an idle queue", |s| s.in_flight == 0).await;

        q.sched.dispatch(req(q.q_id, d)).unwrap();
        let seen = events_until(&mut sub, done_of(d)).await;
        assert!(
            !ids_of(&seen, "action.done").contains(&a.to_string()),
            "the execution the first clear kept must be the one the second clear cancels"
        );
        q.sched.shutdown();
    }
}

mod held_buffer {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn bypass_dispatch_jumps_it_keeping_its_order() {
        let (a, b, z) = (ActionId::new(), ActionId::new(), ActionId::new());
        let q = gated_queue(1, &[a, b, z]).await;
        q.gate.open();
        let mut sub = q.bus.subscribe();

        q.sched.set_mode(q.q_id, QueueMode::HOLDING).await.unwrap();
        for id in [a, b] {
            q.sched.dispatch(req(q.q_id, id)).unwrap();
        }
        settle(&q.sched, q.q_id, "two held tasks", |s| s.pending == 2).await;

        q.sched
            .dispatch(SchedulerRequest {
                admission: QueueAdmission {
                    bypass_pause: true,
                    run_alongside: false,
                },
                ..req(q.q_id, z)
            })
            .unwrap();

        let jumped = events_until(&mut sub, done_of(z)).await;
        assert_eq!(
            ids_of(&jumped, "action.start"),
            vec![z.to_string()],
            "only the bypassing task may run while the queue is held"
        );

        q.sched.set_mode(q.q_id, QueueMode::RUNNING).await.unwrap();
        let resumed = events_until(&mut sub, done_of(b)).await;
        assert_eq!(
            ids_of(&resumed, "action.start"),
            vec![a.to_string(), b.to_string()],
            "the tasks the bypass jumped must keep their arrival order"
        );
        q.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn dispatch_filling_last_free_slot_is_buffered() {
        let a = ActionId::new();
        let q = gated_queue(1, &[a]).await;
        q.sched.set_mode(q.q_id, QueueMode::HOLDING).await.unwrap();
        for _ in 0..MAX_PENDING_PER_QUEUE - 1 {
            q.sched.dispatch(req(q.q_id, a)).unwrap();
        }

        q.sched.dispatch(req(q.q_id, a)).unwrap();

        let at_cap = state_of(&q.sched, q.q_id).await;
        assert_eq!(
            at_cap.pending, MAX_PENDING_PER_QUEUE,
            "the dispatch filling the last free slot must be buffered, not skipped"
        );
        assert_eq!(
            at_cap.overflowed, 0,
            "filling the last free slot must not count as an overflow"
        );
        q.sched.shutdown();
    }
}

mod lowered_concurrency {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keeps_running_executions_counted() {
        let (q, _) = three_running_on_a_queue_of_four(&[]).await;

        q.sched.reconfigure(queue_with(q.q_id, 1)).await.unwrap();

        assert_eq!(
            state_of(&q.sched, q.q_id).await.in_flight,
            3,
            "executions started under the old limit must stay in flight"
        );
        q.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn clear_cancels_executions_started_under_old_limit() {
        let d = ActionId::new();
        let (q, running) = three_running_on_a_queue_of_four(&[d]).await;
        let mut sub = q.bus.subscribe();

        q.sched.reconfigure(queue_with(q.q_id, 1)).await.unwrap();
        q.sched
            .clear(q.q_id, forge_engine::ClearMode::CancelCurrent)
            .await
            .unwrap();
        q.gate.open();
        q.sched.dispatch(req(q.q_id, d)).unwrap();

        let seen = events_until(&mut sub, done_of(d)).await;
        let done = ids_of(&seen, "action.done");
        for id in running {
            assert!(
                !done.contains(&id.to_string()),
                "clear must cancel every execution started before the concurrency change"
            );
        }
        q.sched.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn starts_nothing_new_while_running_count_exceeds_limit() {
        let d = ActionId::new();
        let (q, _) = three_running_on_a_queue_of_four(&[d]).await;

        q.sched.reconfigure(queue_with(q.q_id, 1)).await.unwrap();
        q.sched.dispatch(req(q.q_id, d)).unwrap();
        quiesce().await;

        let state = state_of(&q.sched, q.q_id).await;
        assert_eq!(
            (state.in_flight, state.pending),
            (3, 1),
            "a queue lowered to 1 with 3 running must hold the new dispatch back"
        );
        q.sched.shutdown();
    }
}

mod widened_concurrency {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fills_new_slots_from_buffer() {
        let actions = [
            ActionId::new(),
            ActionId::new(),
            ActionId::new(),
            ActionId::new(),
        ];
        let q = gated_queue(1, &actions).await;
        for id in actions {
            q.sched.dispatch(req(q.q_id, id)).unwrap();
        }
        settle(&q.sched, q.q_id, "one running, three buffered", |s| {
            s.in_flight == 1 && s.pending == 3
        })
        .await;

        q.sched.reconfigure(queue_with(q.q_id, 4)).await.unwrap();

        settle(&q.sched, q.q_id, "four running", |s| {
            s.in_flight == 4 && s.pending == 0
        })
        .await;
        q.sched.shutdown();
    }
}
