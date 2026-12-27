#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use forge_storage::RunRefusal;
use forge_test_support::{FixedClock, fixed_now};
use rstest::rstest;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::MAX_PENDING_PER_QUEUE;
use forge_engine::{
    ActionCancelRegistry, Catalog, CatchUpSettle, EngineError, HandOff, QueueAdmission, QueueMode,
    QueueScheduler, QueueSchedulerHandle, ScheduleDue, ScheduleRequest, ScheduledRunsHandle,
    ScheduledRunsParts, SchedulerRequest, WaitingRuns, spawn_action_engine, spawn_scheduled_runs,
};
use forge_engine::{
    CATCH_UP_SETTLE_LIMIT, MAX_LATE_TOLERANCE, MAX_PENDING_SCHEDULED_RUNS,
    MAX_PENDING_SCHEDULED_RUNS_PER_ACTION, MAX_SCHEDULE_DELAY, MAX_SCHEDULE_KEY_CHARS,
    MAX_SCHEDULED_ARGS_BYTES, MIN_LATE_TOLERANCE, MIN_SCHEDULE_DELAY, SCHEDULED_AT_VARIABLE,
    SCHEDULED_DUE_AT_VARIABLE, SCHEDULED_KEY_VARIABLE, SCHEDULED_LATE_SECONDS_VARIABLE,
    SCHEDULED_RUN_DUE_KIND, WALL_CLOCK_RECHECK,
};
use forge_events::{Event, EventSource};
use forge_registry::SubActionRegistry;
use forge_storage::MockActionRepo;
use forge_storage::MockHistoryRepo;
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::{
    CatalogRevision, DataProvider, MissedRunPolicy, MockScheduledRunRepo, ScheduledRun,
    ScheduledRunId, ScheduledRunOutcome, ScheduledRunPlacement, ScheduledRunRepo, ScheduledRunSpec,
    ScheduledRunState, StorageError,
};
use forge_types::{
    Action, ActionId, ArgStack, EventId, ExecutionContext, ExecutionMetadata, Queue, QueueId,
    RehearsalKind, Variant,
};
use forge_types::{DataOrigin, PlatformId, WallClock};
use tempfile::TempDir;
use time::OffsetDateTime;
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::{Instant, timeout};

const DEADLINE: Duration = Duration::from_secs(30);
const RUNTIME_IDLE_TICK: Duration = Duration::from_millis(1);
const FIVE_MINUTES: Duration = Duration::from_secs(5 * 60);
const ONE_SECOND: Duration = Duration::from_secs(1);

fn spec(target: ActionId, due_at: OffsetDateTime) -> ScheduledRunSpec {
    ScheduledRunSpec {
        target_action_id: target,
        due_at,
        key: None,
        missed_run_policy: MissedRunPolicy::RunLateOnce,
        args: BTreeMap::new(),
        scheduled_by_action: None,
        scheduled_by_run: None,
        trigger_event_id: None,
        replay: false,
        scheduled_at: fixed_now() - Duration::from_secs(3_600),
        label: "follow-up".to_owned(),
        data_origin: forge_types::DataOrigin::Local,
    }
}

fn overdue(target: ActionId, late: Duration) -> ScheduledRunSpec {
    spec(target, fixed_now() - late)
}

fn request(target: ActionId) -> ScheduleRequest {
    ScheduleRequest {
        target_action_id: target,
        due: ScheduleDue::After(FIVE_MINUTES),
        key: None,
        missed_run_policy: MissedRunPolicy::RunLateOnce,
        args: BTreeMap::new(),
        scheduled_by_action: None,
        scheduled_by_run: None,
        trigger_event_id: None,
        cause: None,
    }
}

fn error_kind(error: &EngineError) -> &'static str {
    match error {
        EngineError::ScheduleUnknownAction => "unknown_action",
        EngineError::DelayTooShort => "delay_too_short",
        EngineError::DueTooSoon => "due_too_soon",
        EngineError::DelayTooLong => "delay_too_long",
        EngineError::LateToleranceOutOfRange => "late_tolerance_out_of_range",
        EngineError::KeyTooLong => "key_too_long",
        EngineError::ArgsTooLarge { .. } => "args_too_large",
        EngineError::ArgsNotStorable(_) => "args_not_storable",
        EngineError::PendingCapReached => "pending_cap_reached",
        EngineError::ActionPendingCapReached => "action_pending_cap_reached",
        EngineError::SchedulerStopped => "scheduler_stopped",
        EngineError::Storage(_) => "storage",
        _ => "other",
    }
}

struct Harness {
    dp: Arc<dyn DataProvider>,
    _media: TempDir,
    bus: Arc<EventBus>,
    catalog: Arc<Catalog>,
    queues: QueueSchedulerHandle,
    queue_id: QueueId,
    runs: mpsc::UnboundedReceiver<ExecutionContext>,
}

impl Harness {
    async fn new() -> Self {
        let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
            .await
            .into_parts();
        let dp: Arc<dyn DataProvider> = Arc::new(backend);
        let queue = Queue {
            id: QueueId::new(),
            name: "scheduled".to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::new(8).unwrap(),
        };
        dp.queue_repo().save(&queue).await.unwrap();
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let catalog = Catalog::new(
            dp.action_repo(),
            dp.trigger_instance_repo(),
            dp.catalog_revision(),
        );
        let (runs_tx, runs) = mpsc::unbounded_channel();
        let mut history = MockHistoryRepo::new();
        history.expect_save_batch().returning(move |contexts| {
            for context in contexts {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = runs_tx.send(context.clone());
            }
            Ok(())
        });
        let engine = spawn_action_engine(forge_engine::ActionEngineParts {
            bus: Arc::clone(&bus),
            catalog: Arc::clone(&catalog),
            actions: dp.action_repo(),
            history: Arc::new(history),
            sub_action_registry: Arc::new(SubActionRegistry::new()),
            cancel_registry: Arc::new(ActionCancelRegistry::new()),
            date_names: forge_bus::DateNamesHandle::default(),
            config: forge_engine::EngineTunables::default(),
        });
        let queues = QueueScheduler::spawn(engine, Arc::clone(&bus), vec![queue.clone()]);
        Self {
            dp,
            _media: media,
            bus,
            catalog,
            queues,
            queue_id: queue.id,
            runs,
        }
    }

    fn repo(&self) -> Arc<dyn ScheduledRunRepo> {
        self.dp.scheduled_run_repo()
    }

    fn start(&self, catch_up: CatchUpSettle) -> ScheduledRunsHandle {
        spawn_scheduled_runs(self.parts(self.repo(), Arc::new(FixedClock), catch_up))
    }

    fn start_with(
        &self,
        repo: Arc<dyn ScheduledRunRepo>,
        clock: Arc<dyn WallClock>,
    ) -> ScheduledRunsHandle {
        spawn_scheduled_runs(self.parts(repo, clock, CatchUpSettle::immediately()))
    }

    fn parts(
        &self,
        repo: Arc<dyn ScheduledRunRepo>,
        clock: Arc<dyn WallClock>,
        catch_up: CatchUpSettle,
    ) -> ScheduledRunsParts {
        ScheduledRunsParts {
            repo,
            revision: self.dp.scheduled_run_revision(),
            catalog: Arc::clone(&self.catalog),
            actions: self.dp.action_repo(),
            queues: self.queues.clone(),
            bus: Arc::clone(&self.bus),
            clock,
            catch_up,
        }
    }

    async fn set_mode(&self, mode: QueueMode) {
        self.queues.set_mode(self.queue_id, mode).await.unwrap();
    }

    async fn action(&self, shape: impl FnOnce(&mut Action)) -> Action {
        let mut action = forge_test_support::sequential_action(
            ActionId::new(),
            "follow-up",
            self.queue_id,
            Vec::new(),
        );
        shape(&mut action);
        self.dp.action_repo().save(&action).await.unwrap();
        action
    }

    async fn place(&self, spec: &ScheduledRunSpec) -> ScheduledRunId {
        self.repo().schedule(spec).await.unwrap().id
    }

    async fn row(&self, id: ScheduledRunId) -> ScheduledRun {
        self.repo().get(id).await.unwrap().expect("the run exists")
    }

    async fn handed_off(&self, handle: &ScheduledRunsHandle, id: ScheduledRunId) -> ScheduledRun {
        let mut changes = self.dp.scheduled_run_revision().subscribe();
        timeout(DEADLINE, async {
            while self.row(id).await.state == ScheduledRunState::Pending {
                changes.changed().await;
            }
        })
        .await
        .expect("the run never left pending");
        barrier(handle).await;
        self.row(id).await
    }

    async fn next_run(&mut self) -> ExecutionContext {
        timeout(DEADLINE, self.runs.recv())
            .await
            .expect("no run was recorded")
            .expect("the run history closed")
    }

    async fn fill_queue(&self, action: &Action, count: usize) {
        for _ in 0..count {
            self.queues
                .dispatch(SchedulerRequest {
                    queue_id: self.queue_id,
                    action_id: action.id,
                    trigger_event_id: EventId::new(),
                    trigger_kind: None,
                    manual_test: false,
                    initial_args: ArgStack::new(),
                    admission: QueueAdmission::default(),
                })
                .unwrap();
        }
    }
}

async fn barrier(handle: &ScheduledRunsHandle) {
    let served = timeout(DEADLINE, handle.run_now(ScheduledRunId::new(i64::MAX)))
        .await
        .expect("the scheduler stopped serving commands")
        .unwrap();
    assert_eq!(served, HandOff::NotPending);
}

fn outcome(run: &ScheduledRun) -> (ScheduledRunState, Option<&str>) {
    (run.state, run.outcome_reason.map(RunRefusal::code))
}

async fn waiting_for(handle: &ScheduledRunsHandle, ids: &[ScheduledRunId]) {
    let mut watch = handle.watch_waiting_for_queue();
    timeout(DEADLINE, async {
        let mut waiting = watch.current();
        while !ids.iter().all(|id| waiting.contains(id)) {
            waiting = watch.changed().await.expect("the scheduler stopped");
        }
    })
    .await
    .expect("the runs never started waiting for their queue");
}

fn due_order(bus: &EventBus) -> Vec<i64> {
    let mut order: Vec<i64> = bus
        .recent(16)
        .into_iter()
        .filter(|event| event.kind == SCHEDULED_RUN_DUE_KIND)
        .filter_map(|event| event.payload["scheduled_run_id"].as_i64())
        .collect();
    order.reverse();
    order
}

struct ProvenanceRun {
    harness: Harness,
    context: ExecutionContext,
    run_id: ScheduledRunId,
    cause: EventId,
    scheduled_by: ActionId,
    spec: ScheduledRunSpec,
    observed: Vec<Event>,
}

const LATE_BY: Duration = Duration::from_secs(90);

async fn provenance_run() -> ProvenanceRun {
    let mut harness = Harness::new().await;
    let action = harness.action(|_| {}).await;
    let cause = Event::new(
        EventSource::Twitch,
        "twitch.channel.follow",
        serde_json::Value::Null,
    );
    harness.bus.publish(cause.clone());
    let scheduled_by = ActionId::new();
    let mut late_run = overdue(action.id, LATE_BY);
    late_run.key = Some("follow:alice".to_owned());
    late_run.scheduled_by_action = Some(scheduled_by);
    let scheduling_run = EventId::new();
    late_run.scheduled_by_run = Some(scheduling_run);
    late_run.trigger_event_id = Some(cause.id);
    late_run.args = BTreeMap::from([
        ("greeting".to_owned(), Variant::String("hi".to_owned())),
        (
            SCHEDULED_KEY_VARIABLE.to_owned(),
            Variant::String("stale".to_owned()),
        ),
        (
            SCHEDULED_LATE_SECONDS_VARIABLE.to_owned(),
            Variant::Int(999),
        ),
    ]);
    let run_id = harness.place(&late_run).await;
    let mut subscription = harness.bus.subscribe();

    let _handle = harness.start(CatchUpSettle::immediately());

    let context = harness.next_run().await;
    let mut observed = Vec::new();
    while let Ok(Some(event)) = subscription.try_recv() {
        observed.push(event);
    }
    ProvenanceRun {
        harness,
        context,
        run_id,
        cause: cause.id,
        scheduled_by,
        spec: late_run,
        observed,
    }
}

fn scheduled_event_id(context: &ExecutionContext) -> EventId {
    match &context.metadata {
        ExecutionMetadata::Scheduled { event_id, .. } => Some(*event_id),
        _ => None,
    }
    .expect("the run carries scheduled metadata")
}

fn platform_event(source: EventSource) -> Event {
    Event::new(source, "chat.message", serde_json::Value::Null)
}

async fn place_pending(harness: &Harness, target: ActionId, count: u64, key: Option<&str>) {
    for _ in 0..count {
        harness
            .place(&spec(target, fixed_now() + MAX_SCHEDULE_DELAY))
            .await;
    }
    if let Some(key) = key {
        let mut keyed = spec(target, fixed_now() + MAX_SCHEDULE_DELAY);
        keyed.key = Some(key.to_owned());
        harness.place(&keyed).await;
    }
}

fn mock_parts(
    repo: MockScheduledRunRepo,
    revision: CatalogRevision,
    catch_up: CatchUpSettle,
) -> ScheduledRunsParts {
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let catalog = Catalog::new(
        Arc::new(MockActionRepo::new()),
        Arc::new(MockTriggerInstanceRepo::new()),
        CatalogRevision::new(),
    );
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: Arc::clone(&catalog),
        actions: Arc::new(MockActionRepo::new()),
        history: Arc::new(MockHistoryRepo::new()),
        sub_action_registry: Arc::new(SubActionRegistry::new()),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    ScheduledRunsParts {
        repo: Arc::new(repo),
        revision,
        catalog,
        actions: Arc::new(MockActionRepo::new()),
        queues: QueueScheduler::spawn(engine, Arc::clone(&bus), Vec::new()),
        bus,
        clock: Arc::new(FixedClock),
        catch_up,
    }
}

struct ShiftingClock(AtomicU64);

impl ShiftingClock {
    fn new() -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(0)))
    }

    fn advance(&self, by: Duration) {
        self.0.fetch_add(by.as_secs(), Ordering::SeqCst);
    }
}

impl WallClock for ShiftingClock {
    fn now(&self) -> OffsetDateTime {
        fixed_now() + Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

struct MidPassResume {
    queues: QueueSchedulerHandle,
    queue_id: QueueId,
    armed: AtomicBool,
    reads_since_armed: AtomicUsize,
    resumed: AtomicBool,
}

impl MidPassResume {
    fn arm(&self) {
        self.reads_since_armed.store(0, Ordering::SeqCst);
        self.armed.store(true, Ordering::SeqCst);
    }
}

impl WallClock for MidPassResume {
    fn now(&self) -> OffsetDateTime {
        if self.armed.load(Ordering::SeqCst)
            && self.reads_since_armed.fetch_add(1, Ordering::SeqCst) == 1
        {
            self.armed.store(false, Ordering::SeqCst);
            tokio::task::block_in_place(|| {
                Handle::current().block_on(self.queues.set_mode(self.queue_id, QueueMode::RUNNING))
            })
            .unwrap();
            self.resumed.store(true, Ordering::SeqCst);
        }
        fixed_now()
    }
}

enum RepoHook {
    ArmOnFirstListDue(Arc<MidPassResume>),
    SetModeOnFirstClaim(QueueSchedulerHandle, QueueId, QueueMode),
    HoldFirstClaim(HeldClaim),
}

struct HeldClaim {
    entered: Mutex<Option<oneshot::Sender<()>>>,
    release: Arc<Notify>,
}

struct HookedRepo {
    inner: Arc<dyn ScheduledRunRepo>,
    hook: RepoHook,
    fired: AtomicBool,
}

impl HookedRepo {
    fn wrap(inner: Arc<dyn ScheduledRunRepo>, hook: RepoHook) -> Arc<dyn ScheduledRunRepo> {
        Arc::new(Self {
            inner,
            hook,
            fired: AtomicBool::new(false),
        })
    }
}

#[async_trait]
impl ScheduledRunRepo for HookedRepo {
    async fn schedule(
        &self,
        spec: &ScheduledRunSpec,
    ) -> Result<ScheduledRunPlacement, StorageError> {
        self.inner.schedule(spec).await
    }

    async fn get(&self, id: ScheduledRunId) -> Result<Option<ScheduledRun>, StorageError> {
        self.inner.get(id).await
    }

    async fn list_pending(&self) -> Result<Vec<ScheduledRun>, StorageError> {
        self.inner.list_pending().await
    }

    async fn list_due(&self, now: OffsetDateTime) -> Result<Vec<ScheduledRun>, StorageError> {
        let due = self.inner.list_due(now).await?;
        if let RepoHook::ArmOnFirstListDue(clock) = &self.hook
            && !self.fired.swap(true, Ordering::SeqCst)
        {
            clock.arm();
        }
        Ok(due)
    }

    async fn fail_unreadable_due(
        &self,
        now: OffsetDateTime,
        reason: RunRefusal,
    ) -> Result<Vec<ScheduledRunId>, StorageError> {
        self.inner.fail_unreadable_due(now, reason).await
    }

    async fn next_due(&self) -> Result<Option<OffsetDateTime>, StorageError> {
        self.inner.next_due().await
    }

    async fn claim(
        &self,
        id: ScheduledRunId,
        claimed_at: OffsetDateTime,
    ) -> Result<Option<ScheduledRun>, StorageError> {
        if let RepoHook::SetModeOnFirstClaim(queues, queue_id, mode) = &self.hook
            && !self.fired.swap(true, Ordering::SeqCst)
        {
            queues.set_mode(*queue_id, *mode).await.unwrap();
        }
        if let RepoHook::HoldFirstClaim(held) = &self.hook
            && !self.fired.swap(true, Ordering::SeqCst)
        {
            if let Some(entered) = held.entered.lock().unwrap().take() {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = entered.send(());
            }
            held.release.notified().await;
        }
        self.inner.claim(id, claimed_at).await
    }

    async fn cancel(&self, id: ScheduledRunId, at: OffsetDateTime) -> Result<bool, StorageError> {
        self.inner.cancel(id, at).await
    }

    async fn cancel_by_key(&self, key: &str, at: OffsetDateTime) -> Result<bool, StorageError> {
        self.inner.cancel_by_key(key, at).await
    }

    async fn settle(
        &self,
        id: ScheduledRunId,
        outcome: ScheduledRunOutcome,
        reason: Option<RunRefusal>,
        at: OffsetDateTime,
    ) -> Result<bool, StorageError> {
        self.inner.settle(id, outcome, reason, at).await
    }

    async fn list_recent_resolved(&self, limit: usize) -> Result<Vec<ScheduledRun>, StorageError> {
        self.inner.list_recent_resolved(limit).await
    }

    async fn prune_resolved_before(
        &self,
        cutoff: OffsetDateTime,
        chunk_rows: u32,
    ) -> Result<u64, StorageError> {
        self.inner.prune_resolved_before(cutoff, chunk_rows).await
    }

    async fn count_pending(&self) -> Result<u64, StorageError> {
        self.inner.count_pending().await
    }

    async fn count_pending_for_action(&self, action_id: ActionId) -> Result<u64, StorageError> {
        self.inner.count_pending_for_action(action_id).await
    }
}

#[derive(Debug, Clone, Copy)]
enum TargetShape {
    Disabled,
    Archived,
    NeverExisted,
    QueueNotRunning,
}

async fn target_of(harness: &Harness, shape: TargetShape) -> ActionId {
    match shape {
        TargetShape::Disabled => harness.action(|action| action.enabled = false).await.id,
        TargetShape::Archived => {
            let id = harness.action(|_| {}).await.id;
            assert!(harness.dp.action_repo().archive(id).await.unwrap());
            id
        }
        TargetShape::NeverExisted => ActionId::new(),
        TargetShape::QueueNotRunning => {
            let unscheduled = Queue {
                id: QueueId::new(),
                name: "not running".to_owned(),
                description: String::new(),
                concurrency: std::num::NonZeroU32::MIN,
            };
            harness.dp.queue_repo().save(&unscheduled).await.unwrap();
            harness
                .action(|action| action.queue_id = unscheduled.id)
                .await
                .id
        }
    }
}

fn never_settling() -> (oneshot::Sender<()>, CatchUpSettle) {
    let (release, settled) = oneshot::channel::<()>();
    let settle = CatchUpSettle::when(async move {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "only completion matters here"
        )]
        let _ = settled.await;
    });
    (release, settle)
}

async fn run_now(handle: &ScheduledRunsHandle, id: ScheduledRunId) -> HandOff {
    timeout(DEADLINE, handle.run_now(id))
        .await
        .unwrap()
        .unwrap()
}

async fn schedule_kind(
    handle: &ScheduledRunsHandle,
    request: ScheduleRequest,
) -> Result<(), &'static str> {
    handle
        .schedule(request)
        .await
        .map(|_| ())
        .map_err(|error| error_kind(&error))
}

fn trigger_request(harness: &Harness, action: &Action, trigger: EventId) -> SchedulerRequest {
    SchedulerRequest {
        queue_id: harness.queue_id,
        action_id: action.id,
        trigger_event_id: trigger,
        trigger_kind: None,
        manual_test: false,
        initial_args: ArgStack::new(),
        admission: QueueAdmission::default(),
    }
}

#[derive(Debug, Clone, Copy)]
enum KeyHolder {
    Nobody,
    Target,
    OtherAction,
}

async fn hold_key(harness: &Harness, holder: KeyHolder, target: ActionId) {
    match holder {
        KeyHolder::Nobody => {}
        KeyHolder::Target => place_pending(harness, target, 0, Some("k")).await,
        KeyHolder::OtherAction => place_pending(harness, ActionId::new(), 0, Some("k")).await,
    }
}

#[derive(Debug, Clone, Copy)]
enum Causes {
    Neither,
    CauseOnBus,
    TriggerOnBus,
    NeitherOnBus,
}

mod catch_up {
    use super::*;

    #[rstest]
    #[case::holding(QueueMode::HOLDING, false)]
    #[case::paused_with_bypass(QueueMode::PAUSED, true)]
    #[tokio::test]
    async fn dispatches_into_accepting_queue(#[case] mode: QueueMode, #[case] bypass_pause: bool) {
        let harness = Harness::new().await;
        harness.set_mode(mode).await;
        let action = harness
            .action(|action| action.bypass_pause = bypass_pause)
            .await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;

        let handle = harness.start(CatchUpSettle::immediately());

        let run = harness.handed_off(&handle, id).await;
        assert_eq!(outcome(&run), (ScheduledRunState::Dispatched, None));
    }

    #[rstest]
    #[case::paused(QueueMode::PAUSED)]
    #[case::draining(QueueMode::DRAINING)]
    #[tokio::test]
    async fn stays_pending_until_refusing_queue_resumes(#[case] mode: QueueMode) {
        let harness = Harness::new().await;
        harness.set_mode(mode).await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let handle = harness.start(CatchUpSettle::immediately());
        waiting_for(&handle, &[id]).await;
        let while_refused = harness.row(id).await.state;

        harness.set_mode(QueueMode::RUNNING).await;

        let after_resume = harness.handed_off(&handle, id).await.state;
        assert_eq!(
            (while_refused, after_resume),
            (ScheduledRunState::Pending, ScheduledRunState::Dispatched)
        );
    }

    #[rstest]
    #[case::disabled(
        TargetShape::Disabled,
        ScheduledRunState::Skipped,
        RunRefusal::ActionDisabled
    )]
    #[case::archived(
        TargetShape::Archived,
        ScheduledRunState::Failed,
        RunRefusal::ActionNotFound
    )]
    #[case::never_existed(
        TargetShape::NeverExisted,
        ScheduledRunState::Failed,
        RunRefusal::ActionNotFound
    )]
    #[case::queue_not_running(
        TargetShape::QueueNotRunning,
        ScheduledRunState::Failed,
        RunRefusal::QueueNotFound
    )]
    #[tokio::test]
    async fn settles_unrunnable_target_with_matching_reason(
        #[case] shape: TargetShape,
        #[case] state: ScheduledRunState,
        #[case] reason: RunRefusal,
    ) {
        let harness = Harness::new().await;
        let target = target_of(&harness, shape).await;
        let id = harness.place(&overdue(target, FIVE_MINUTES)).await;

        let handle = harness.start(CatchUpSettle::immediately());

        let run = harness.handed_off(&handle, id).await;
        assert_eq!(outcome(&run), (state, Some(reason.code())));
    }

    #[rstest]
    #[case::one_below_cap(MAX_PENDING_PER_QUEUE - 1, (ScheduledRunState::Dispatched, None))]
    #[case::at_cap(
        MAX_PENDING_PER_QUEUE,
        (ScheduledRunState::Failed, Some(RunRefusal::QueueOverflow.code()))
    )]
    #[tokio::test]
    async fn refuses_run_only_once_queue_is_full(
        #[case] already_pending: usize,
        #[case] expected: (ScheduledRunState, Option<&'static str>),
    ) {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::HOLDING).await;
        let action = harness.action(|_| {}).await;
        harness.fill_queue(&action, already_pending).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;

        let handle = harness.start(CatchUpSettle::immediately());

        let run = harness.handed_off(&handle, id).await;
        assert_eq!(outcome(&run), expected);
    }

    #[tokio::test]
    async fn waits_for_integrations_to_settle() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let (release, settle) = never_settling();
        let handle = harness.start(settle);
        for _ in 0..8 {
            barrier(&handle).await;
        }
        let before_settle = harness.row(id).await.state;

        release.send(()).unwrap();

        let after_settle = harness.handed_off(&handle, id).await.state;
        assert_eq!(
            (before_settle, after_settle),
            (ScheduledRunState::Pending, ScheduledRunState::Dispatched)
        );
    }

    #[tokio::test]
    async fn serves_schedule_while_waiting_to_settle() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let (_never_settles, settle) = never_settling();
        let handle = harness.start(settle);

        let placed = timeout(DEADLINE, handle.schedule(request(action.id)))
            .await
            .unwrap();

        assert!(placed.is_ok(), "{placed:?}");
    }

    #[tokio::test]
    async fn serves_run_now_while_waiting_to_settle() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let id = harness
            .place(&spec(action.id, fixed_now() + FIVE_MINUTES))
            .await;
        let (_never_settles, settle) = never_settling();
        let handle = harness.start(settle);

        assert_eq!(run_now(&handle, id).await, HandOff::Dispatched);
    }

    #[tokio::test]
    async fn hands_off_by_due_time_then_insertion_order() {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::HOLDING).await;
        let action = harness.action(|_| {}).await;
        let one_minute = Duration::from_secs(60);
        let newest = harness.place(&overdue(action.id, one_minute)).await;
        let oldest = harness.place(&overdue(action.id, one_minute * 3)).await;
        let middle = harness.place(&overdue(action.id, one_minute * 2)).await;
        let oldest_tie = harness.place(&overdue(action.id, one_minute * 3)).await;

        let handle = harness.start(CatchUpSettle::immediately());
        for id in [newest, oldest, middle, oldest_tie] {
            harness.handed_off(&handle, id).await;
        }

        assert_eq!(
            due_order(&harness.bus),
            [oldest, oldest_tie, middle, newest].map(ScheduledRunId::get)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn starts_at_settle_limit_when_integrations_never_settle() {
        let (passes_tx, mut passes) = mpsc::unbounded_channel();
        let mut repo = MockScheduledRunRepo::new();
        repo.expect_next_due()
            .returning(|| Ok(Some(fixed_now() - FIVE_MINUTES)));
        repo.expect_fail_unreadable_due().returning(move |_, _| {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = passes_tx.send(Instant::now());
            Ok(Vec::new())
        });
        repo.expect_list_due().returning(|_| Ok(Vec::new()));
        let began = Instant::now();

        let _handle = spawn_scheduled_runs(mock_parts(
            repo,
            CatalogRevision::new(),
            CatchUpSettle::when(std::future::pending()),
        ));

        let first_pass = timeout(CATCH_UP_SETTLE_LIMIT * 2, passes.recv())
            .await
            .expect("catch-up never started")
            .unwrap();
        let waited = first_pass - began;
        assert!(
            (CATCH_UP_SETTLE_LIMIT..CATCH_UP_SETTLE_LIMIT + ONE_SECOND).contains(&waited),
            "{waited:?}"
        );
    }
}

mod lateness {
    use super::*;

    #[rstest]
    #[case::skip_policy_at_tolerance(
        MissedRunPolicy::SkipIfLateBy(MIN_LATE_TOLERANCE),
        MIN_LATE_TOLERANCE,
        (ScheduledRunState::Dispatched, None)
    )]
    #[case::skip_policy_beyond_tolerance(
        MissedRunPolicy::SkipIfLateBy(MIN_LATE_TOLERANCE),
        MIN_LATE_TOLERANCE + ONE_SECOND,
        (ScheduledRunState::Skipped, Some(RunRefusal::Missed.code()))
    )]
    #[case::run_late_once_at_max_delay(
        MissedRunPolicy::RunLateOnce,
        MAX_SCHEDULE_DELAY,
        (ScheduledRunState::Dispatched, None)
    )]
    #[tokio::test]
    async fn missed_run_policy_decides_outcome(
        #[case] policy: MissedRunPolicy,
        #[case] late: Duration,
        #[case] expected: (ScheduledRunState, Option<&'static str>),
    ) {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::HOLDING).await;
        let action = harness.action(|_| {}).await;
        let mut late_run = overdue(action.id, late);
        late_run.missed_run_policy = policy;
        let id = harness.place(&late_run).await;

        let handle = harness.start(CatchUpSettle::immediately());

        let run = harness.handed_off(&handle, id).await;
        assert_eq!(outcome(&run), expected);
    }
}

mod provenance {
    use super::*;

    #[tokio::test]
    async fn run_history_carries_scheduled_origin() {
        let run = provenance_run().await;

        let origin = match run.context.metadata {
            ExecutionMetadata::Scheduled {
                scheduled_run_id,
                scheduled_by_action,
                scheduled_by_run,
                ..
            } => Some((scheduled_run_id, scheduled_by_action, scheduled_by_run)),
            _ => None,
        };
        assert_eq!(
            origin,
            Some((
                run.run_id.get(),
                Some(run.scheduled_by),
                run.spec.scheduled_by_run
            ))
        );
    }

    #[tokio::test]
    async fn run_trigger_is_recorded_due_event_caused_by_original_trigger() {
        let run = provenance_run().await;

        let recorded = run
            .harness
            .bus
            .lookup(scheduled_event_id(&run.context))
            .expect("the due event is in the lineage ring");

        assert_eq!(
            (recorded.kind.as_str(), recorded.caused_by),
            (SCHEDULED_RUN_DUE_KIND, Some(run.cause))
        );
    }

    #[tokio::test]
    async fn recorded_due_event_never_reaches_bus_subscribers() {
        let run = provenance_run().await;

        let delivered: Vec<&str> = run
            .observed
            .iter()
            .map(|event| event.kind.as_str())
            .filter(|kind| *kind == SCHEDULED_RUN_DUE_KIND)
            .collect();

        assert!(delivered.is_empty(), "{delivered:?}");
    }

    #[tokio::test]
    async fn variables_override_same_named_snapshot_entries() {
        let run = provenance_run().await;

        let seen: BTreeMap<&str, Option<Variant>> = [
            "greeting",
            SCHEDULED_AT_VARIABLE,
            SCHEDULED_DUE_AT_VARIABLE,
            SCHEDULED_LATE_SECONDS_VARIABLE,
            SCHEDULED_KEY_VARIABLE,
        ]
        .into_iter()
        .map(|name| (name, run.context.arg_stack_snapshot.get(name).cloned()))
        .collect();

        let expected = BTreeMap::from([
            ("greeting", Some(Variant::String("hi".to_owned()))),
            (
                SCHEDULED_AT_VARIABLE,
                Some(Variant::Datetime(run.spec.scheduled_at)),
            ),
            (
                SCHEDULED_DUE_AT_VARIABLE,
                Some(Variant::Datetime(run.spec.due_at)),
            ),
            (
                SCHEDULED_LATE_SECONDS_VARIABLE,
                Some(Variant::Int(i64::try_from(LATE_BY.as_secs()).unwrap())),
            ),
            (
                SCHEDULED_KEY_VARIABLE,
                Some(Variant::String("follow:alice".to_owned())),
            ),
        ]);
        assert_eq!(seen, expected);
    }

    #[tokio::test]
    async fn run_scheduled_from_replay_lands_in_history_as_replay_rehearsal() {
        let mut harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let mut late_run = overdue(action.id, LATE_BY);
        late_run.trigger_event_id = Some(EventId::new());
        late_run.replay = true;
        harness.place(&late_run).await;

        let _handle = harness.start(CatchUpSettle::immediately());

        let context = harness.next_run().await;
        assert!(
            matches!(
                context.metadata,
                ExecutionMetadata::Rehearsal {
                    rehearsal: RehearsalKind::Replay,
                    ..
                }
            ),
            "{:?}",
            context.metadata
        );
    }
}

mod evicted_trigger {
    use super::*;

    #[rstest]
    #[case::live(false)]
    #[case::replay(true)]
    #[tokio::test]
    async fn due_with_start_events_carry_stored_replay_mark(#[case] replay: bool) {
        let mut harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let mut late_run = overdue(action.id, LATE_BY);
        late_run.trigger_event_id = Some(EventId::new());
        late_run.replay = replay;
        harness.place(&late_run).await;
        let mut subscription = harness.bus.subscribe();

        let _handle = harness.start(CatchUpSettle::immediately());

        let context = harness.next_run().await;
        let due_id = match &context.metadata {
            ExecutionMetadata::Scheduled { event_id, .. }
            | ExecutionMetadata::Rehearsal { event_id, .. } => *event_id,
            other => panic!("unexpected run metadata {other:?}"),
        };
        let due = harness
            .bus
            .lookup(due_id)
            .expect("the due event is in the lineage ring");
        let mut start = None;
        while let Ok(Some(event)) = subscription.try_recv() {
            if event.kind == "action.start" {
                start = Some(event);
            }
        }
        let start = start.expect("the run published its start");
        assert_eq!((due.replay, start.replay), (replay, replay));
    }

    #[tokio::test]
    async fn run_fires_with_origin_stored_with_it() {
        let mut harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let mut late_run = overdue(action.id, LATE_BY);
        late_run.trigger_event_id = Some(EventId::new());
        late_run.data_origin = DataOrigin::Platform(PlatformId::YouTube);
        harness.place(&late_run).await;

        let _handle = harness.start(CatchUpSettle::immediately());

        let context = harness.next_run().await;
        let due = harness
            .bus
            .lookup(scheduled_event_id(&context))
            .expect("the due event is in the lineage ring");
        assert_eq!(
            (context.data_origin, due.data_origin),
            (
                DataOrigin::Platform(PlatformId::YouTube),
                DataOrigin::Platform(PlatformId::YouTube)
            )
        );
    }
}

mod triggered_run {
    use super::*;

    #[tokio::test]
    async fn records_trigger_metadata() {
        let mut harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let trigger = EventId::new();

        harness
            .queues
            .dispatch(SchedulerRequest {
                trigger_kind: Some("twitch.channel.follow".to_owned()),
                ..trigger_request(&harness, &action, trigger)
            })
            .unwrap();

        let context = harness.next_run().await;
        assert_eq!(
            context.metadata,
            ExecutionMetadata::Trigger {
                event_id: trigger,
                trigger_kind: Some("twitch.channel.follow".to_owned()),
            }
        );
    }

    #[tokio::test]
    async fn records_origin_of_its_trigger_event_on_bus() {
        let mut harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let trigger = platform_event(EventSource::Kick);
        let trigger_id = trigger.id;
        harness.bus.publish(trigger);

        harness
            .queues
            .dispatch(trigger_request(&harness, &action, trigger_id))
            .unwrap();

        assert_eq!(
            harness.next_run().await.data_origin,
            DataOrigin::Platform(PlatformId::Kick)
        );
    }

    #[tokio::test]
    async fn records_unattributed_origin_when_trigger_is_off_bus() {
        let mut harness = Harness::new().await;
        let action = harness.action(|_| {}).await;

        harness
            .queues
            .dispatch(trigger_request(&harness, &action, EventId::new()))
            .unwrap();

        assert_eq!(
            harness.next_run().await.data_origin,
            DataOrigin::Unattributed
        );
    }
}

mod run_now {
    use super::*;

    #[tokio::test]
    async fn dispatches_pending_run_before_it_is_due() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let mut future = spec(action.id, fixed_now() + MAX_SCHEDULE_DELAY);
        future.missed_run_policy = MissedRunPolicy::SkipIfLateBy(MIN_LATE_TOLERANCE);
        let id = harness.place(&future).await;
        let handle = harness.start(CatchUpSettle::immediately());

        let handed = run_now(&handle, id).await;

        assert_eq!(
            (handed, harness.row(id).await.state),
            (HandOff::Dispatched, ScheduledRunState::Dispatched)
        );
    }

    #[rstest]
    #[case::zero_lateness(SCHEDULED_LATE_SECONDS_VARIABLE, Variant::Int(0))]
    #[case::empty_key(SCHEDULED_KEY_VARIABLE, Variant::String(String::new()))]
    #[tokio::test]
    async fn hand_off_sets_provenance_variable(#[case] name: &str, #[case] expected: Variant) {
        let mut harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let id = harness
            .place(&spec(action.id, fixed_now() + MIN_SCHEDULE_DELAY))
            .await;
        let handle = harness.start(CatchUpSettle::immediately());

        run_now(&handle, id).await;

        let context = harness.next_run().await;
        assert_eq!(context.arg_stack_snapshot.get(name), Some(&expected));
    }

    #[tokio::test]
    async fn reports_not_pending_for_cancelled_run() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let handle = harness.start(CatchUpSettle::immediately());
        let cancelled = harness
            .place(&spec(action.id, fixed_now() + FIVE_MINUTES))
            .await;
        assert!(handle.cancel(cancelled).await.unwrap());

        assert_eq!(run_now(&handle, cancelled).await, HandOff::NotPending);
    }

    #[tokio::test]
    async fn reports_not_pending_for_handed_off_run() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let handle = harness.start(CatchUpSettle::immediately());
        let handed = harness
            .place(&spec(action.id, fixed_now() + FIVE_MINUTES))
            .await;
        assert_eq!(run_now(&handle, handed).await, HandOff::Dispatched);

        assert_eq!(run_now(&handle, handed).await, HandOff::NotPending);
    }

    #[rstest]
    #[case::paused(QueueMode::PAUSED, RunRefusal::QueuePaused)]
    #[case::draining(QueueMode::DRAINING, RunRefusal::QueueDraining)]
    #[tokio::test]
    async fn waiting_run_reports_queue_refusal_staying_pending(
        #[case] mode: QueueMode,
        #[case] reason: RunRefusal,
    ) {
        let harness = Harness::new().await;
        harness.set_mode(mode).await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let handle = harness.start(CatchUpSettle::immediately());
        waiting_for(&handle, &[id]).await;

        let handed = run_now(&handle, id).await;

        assert_eq!(
            (handed, harness.row(id).await.state),
            (HandOff::WaitingForQueue(reason), ScheduledRunState::Pending)
        );
    }
}

mod schedule {
    use super::*;

    #[rstest]
    #[case::delay_one_second_below_min(
        ScheduleDue::After(MIN_SCHEDULE_DELAY - ONE_SECOND),
        Err("delay_too_short")
    )]
    #[case::delay_at_min(
        ScheduleDue::After(MIN_SCHEDULE_DELAY),
        Ok(fixed_now() + MIN_SCHEDULE_DELAY)
    )]
    #[case::delay_at_max(
        ScheduleDue::After(MAX_SCHEDULE_DELAY),
        Ok(fixed_now() + MAX_SCHEDULE_DELAY)
    )]
    #[case::delay_one_second_over_max(
        ScheduleDue::After(MAX_SCHEDULE_DELAY + ONE_SECOND),
        Err("delay_too_long")
    )]
    #[case::instant_in_past(ScheduleDue::At(fixed_now() - ONE_SECOND), Err("due_too_soon"))]
    #[case::instant_one_second_below_min_delay(
        ScheduleDue::At(fixed_now() + MIN_SCHEDULE_DELAY - ONE_SECOND),
        Err("due_too_soon")
    )]
    #[case::instant_at_min_delay(
        ScheduleDue::At(fixed_now() + MIN_SCHEDULE_DELAY),
        Ok(fixed_now() + MIN_SCHEDULE_DELAY)
    )]
    #[case::instant_one_second_over_max_delay(
        ScheduleDue::At(fixed_now() + MAX_SCHEDULE_DELAY + ONE_SECOND),
        Err("delay_too_long")
    )]
    #[tokio::test]
    async fn places_run_only_for_due_within_delay_bounds(
        #[case] due: ScheduleDue,
        #[case] expected: Result<OffsetDateTime, &'static str>,
    ) {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = handle
            .schedule(ScheduleRequest {
                due,
                ..request(action.id)
            })
            .await
            .map(|placement| placement.due_at)
            .map_err(|error| error_kind(&error));

        assert_eq!(placed, expected);
    }

    #[rstest]
    #[case::one_second_below_min(MIN_LATE_TOLERANCE - ONE_SECOND, Err("late_tolerance_out_of_range"))]
    #[case::at_min(MIN_LATE_TOLERANCE, Ok(()))]
    #[case::at_max(MAX_LATE_TOLERANCE, Ok(()))]
    #[case::one_second_over_max(MAX_LATE_TOLERANCE + ONE_SECOND, Err("late_tolerance_out_of_range"))]
    #[tokio::test]
    async fn accepts_late_tolerance_only_within_bounds(
        #[case] tolerance: Duration,
        #[case] expected: Result<(), &'static str>,
    ) {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = schedule_kind(
            &handle,
            ScheduleRequest {
                missed_run_policy: MissedRunPolicy::SkipIfLateBy(tolerance),
                ..request(action.id)
            },
        )
        .await;

        assert_eq!(placed, expected);
    }

    #[rstest]
    #[case::longest_ascii(
        "k".repeat(MAX_SCHEDULE_KEY_CHARS),
        Ok(Some("k".repeat(MAX_SCHEDULE_KEY_CHARS)))
    )]
    #[case::longest_cyrillic(
        "ї".repeat(MAX_SCHEDULE_KEY_CHARS),
        Ok(Some("ї".repeat(MAX_SCHEDULE_KEY_CHARS)))
    )]
    #[case::one_char_over_limit("k".repeat(MAX_SCHEDULE_KEY_CHARS + 1), Err("key_too_long"))]
    #[case::padded_longest(
        format!("  {}  ", "k".repeat(MAX_SCHEDULE_KEY_CHARS)),
        Ok(Some("k".repeat(MAX_SCHEDULE_KEY_CHARS)))
    )]
    #[case::blank("   ".to_owned(), Ok(None))]
    #[tokio::test]
    async fn stores_trimmed_key_counted_in_characters(
        #[case] key: String,
        #[case] expected: Result<Option<String>, &'static str>,
    ) {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = handle
            .schedule(ScheduleRequest {
                key: Some(key),
                ..request(action.id)
            })
            .await
            .map_err(|error| error_kind(&error));
        let stored = match placed {
            Ok(placement) => Ok(harness.row(placement.id).await.spec.key),
            Err(kind) => Err(kind),
        };

        assert_eq!(stored, expected);
    }

    fn filler(len: usize) -> BTreeMap<String, Variant> {
        BTreeMap::from([("blob".to_owned(), Variant::String("x".repeat(len)))])
    }

    fn filler_at_limit() -> usize {
        MAX_SCHEDULED_ARGS_BYTES - serde_json::to_vec(&filler(0)).unwrap().len()
    }

    #[rstest]
    #[case::at_limit(0, Ok(()))]
    #[case::one_byte_over(1, Err(Some(MAX_SCHEDULED_ARGS_BYTES + 1)))]
    #[tokio::test]
    async fn refuses_captured_variables_over_byte_limit(
        #[case] over_limit: usize,
        #[case] expected: Result<(), Option<usize>>,
    ) {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = handle
            .schedule(ScheduleRequest {
                args: filler(filler_at_limit() + over_limit),
                ..request(action.id)
            })
            .await
            .map(|_| ())
            .map_err(|error| match error {
                EngineError::ArgsTooLarge { bytes } => Some(bytes),
                _ => None,
            });

        assert_eq!(placed, expected);
    }

    #[rstest]
    #[case::never_existed(TargetShape::NeverExisted)]
    #[case::archived(TargetShape::Archived)]
    #[tokio::test]
    async fn refuses_unknown_target(#[case] shape: TargetShape) {
        let harness = Harness::new().await;
        let target = target_of(&harness, shape).await;
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = schedule_kind(&handle, request(target)).await;

        assert_eq!(placed, Err("unknown_action"));
    }

    #[tokio::test]
    async fn accepts_disabled_target() {
        let harness = Harness::new().await;
        let target = target_of(&harness, TargetShape::Disabled).await;
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = schedule_kind(&handle, request(target)).await;

        assert_eq!(placed, Ok(()));
    }

    #[rstest]
    #[case::one_under_cap(
        MAX_PENDING_SCHEDULED_RUNS_PER_ACTION - 1,
        KeyHolder::Nobody,
        None,
        Ok(())
    )]
    #[case::at_cap(
        MAX_PENDING_SCHEDULED_RUNS_PER_ACTION,
        KeyHolder::Nobody,
        None,
        Err("action_pending_cap_reached")
    )]
    #[case::at_cap_replacing_own_keyed_run(
        MAX_PENDING_SCHEDULED_RUNS_PER_ACTION - 1,
        KeyHolder::Target,
        Some("k"),
        Ok(())
    )]
    #[case::at_cap_sharing_key_of_other_action(
        MAX_PENDING_SCHEDULED_RUNS_PER_ACTION,
        KeyHolder::OtherAction,
        Some("k"),
        Err("action_pending_cap_reached")
    )]
    #[tokio::test]
    async fn enforces_per_action_pending_cap(
        #[case] unkeyed: u64,
        #[case] key_holder: KeyHolder,
        #[case] request_key: Option<&str>,
        #[case] expected: Result<(), &'static str>,
    ) {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        place_pending(&harness, action.id, unkeyed, None).await;
        hold_key(&harness, key_holder, action.id).await;
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = schedule_kind(
            &handle,
            ScheduleRequest {
                key: request_key.map(str::to_owned),
                ..request(action.id)
            },
        )
        .await;

        assert_eq!(placed, expected);
    }

    #[rstest]
    #[case::one_under_cap(MAX_PENDING_SCHEDULED_RUNS - 1, false, None, Ok(()))]
    #[case::at_cap(MAX_PENDING_SCHEDULED_RUNS, false, None, Err("pending_cap_reached"))]
    #[case::at_cap_replacing_keyed_run(MAX_PENDING_SCHEDULED_RUNS - 1, true, Some("k"), Ok(()))]
    #[tokio::test]
    async fn enforces_global_pending_cap(
        #[case] others: u64,
        #[case] keyed_other: bool,
        #[case] request_key: Option<&str>,
        #[case] expected: Result<(), &'static str>,
    ) {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let others_per_target = MAX_PENDING_SCHEDULED_RUNS / 10;
        for _ in 0..others / others_per_target {
            place_pending(&harness, ActionId::new(), others_per_target, None).await;
        }
        place_pending(
            &harness,
            ActionId::new(),
            others % others_per_target,
            keyed_other.then_some("k"),
        )
        .await;
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = schedule_kind(
            &handle,
            ScheduleRequest {
                key: request_key.map(str::to_owned),
                ..request(action.id)
            },
        )
        .await;

        assert_eq!(placed, expected);
    }

    #[rstest]
    #[case::neither(Causes::Neither, DataOrigin::Local)]
    #[case::cause_on_bus(Causes::CauseOnBus, DataOrigin::Platform(PlatformId::Kick))]
    #[case::only_trigger_on_bus(Causes::TriggerOnBus, DataOrigin::Platform(PlatformId::Twitch))]
    #[case::neither_on_bus(Causes::NeitherOnBus, DataOrigin::Unattributed)]
    #[tokio::test]
    async fn stores_first_known_origin_of_its_causes(
        #[case] causes: Causes,
        #[case] expected: DataOrigin,
    ) {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let kick = platform_event(EventSource::Kick);
        let twitch = platform_event(EventSource::Twitch);
        let (cause, trigger_event_id) = match causes {
            Causes::Neither => (None, None),
            Causes::CauseOnBus => (Some(kick.id), Some(twitch.id)),
            Causes::TriggerOnBus => (Some(EventId::new()), Some(twitch.id)),
            Causes::NeitherOnBus => (Some(EventId::new()), None),
        };
        harness.bus.publish(kick);
        harness.bus.publish(twitch);
        let handle = harness.start(CatchUpSettle::immediately());

        let placed = handle
            .schedule(ScheduleRequest {
                cause,
                trigger_event_id,
                ..request(action.id)
            })
            .await
            .unwrap();

        assert_eq!(harness.row(placed.id).await.spec.data_origin, expected);
    }
}

mod wake_up {
    use super::*;

    #[tokio::test]
    async fn run_placed_behind_scheduler_is_picked_up_on_revision_alone() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let handle = harness.start(CatchUpSettle::immediately());
        barrier(&handle).await;

        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;

        assert_eq!(
            harness.handed_off(&handle, id).await.state,
            ScheduledRunState::Dispatched
        );
    }

    #[tokio::test(start_paused = true)]
    async fn idle_scheduler_rereads_next_due_time_only_on_revision() {
        let reads = Arc::new(AtomicUsize::new(0));
        let mut repo = MockScheduledRunRepo::new();
        let counted = Arc::clone(&reads);
        repo.expect_next_due().returning(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(None)
        });
        let revision = CatalogRevision::new();
        let _handle = spawn_scheduled_runs(mock_parts(
            repo,
            revision.clone(),
            CatchUpSettle::immediately(),
        ));

        tokio::time::advance(Duration::from_secs(24 * 60 * 60)).await;
        tokio::time::sleep(RUNTIME_IDLE_TICK).await;
        let idle = reads.load(Ordering::SeqCst);
        revision.advance();
        tokio::time::sleep(RUNTIME_IDLE_TICK).await;

        assert_eq!((idle, reads.load(Ordering::SeqCst)), (1, 2));
    }
}

mod dispatch_pass {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails_unreadable_due_runs_at_wall_clock_time() {
        let (calls_tx, mut calls) = mpsc::unbounded_channel();
        let mut repo = MockScheduledRunRepo::new();
        repo.expect_next_due()
            .returning(|| Ok(Some(fixed_now() - FIVE_MINUTES)));
        repo.expect_fail_unreadable_due()
            .returning(move |now, reason| {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = calls_tx.send((now, reason));
                Ok(Vec::new())
            });
        repo.expect_list_due().returning(|_| Ok(Vec::new()));

        let _handle = spawn_scheduled_runs(mock_parts(
            repo,
            CatalogRevision::new(),
            CatchUpSettle::immediately(),
        ));

        let first = timeout(DEADLINE, calls.recv()).await.unwrap().unwrap();
        assert_eq!(first, (fixed_now(), RunRefusal::Unreadable));
    }

    #[tokio::test]
    async fn pause_after_intake_check_before_admission_keeps_run_in_its_queue() {
        let mut harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let repo = HookedRepo::wrap(
            harness.repo(),
            RepoHook::SetModeOnFirstClaim(
                harness.queues.clone(),
                harness.queue_id,
                QueueMode::PAUSED,
            ),
        );
        let handle = harness.start_with(repo, Arc::new(FixedClock));
        let state = harness.handed_off(&handle, id).await.state;
        let held = harness.queues.queue_states().await.unwrap()[&harness.queue_id].pending;

        harness.set_mode(QueueMode::RUNNING).await;

        let ran = match harness.next_run().await.metadata {
            ExecutionMetadata::Scheduled {
                scheduled_run_id, ..
            } => Some(scheduled_run_id),
            _ => None,
        };
        assert_eq!(
            (state, held, ran),
            (ScheduledRunState::Dispatched, 1, Some(id.get()))
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn queue_resuming_mid_pass_never_lets_later_run_overtake_earlier_one() {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::PAUSED).await;
        let action = harness.action(|_| {}).await;
        let one_minute = Duration::from_secs(60);
        let earlier = harness.place(&overdue(action.id, one_minute * 3)).await;
        let later = harness.place(&overdue(action.id, one_minute)).await;
        let clock = Arc::new(MidPassResume {
            queues: harness.queues.clone(),
            queue_id: harness.queue_id,
            armed: AtomicBool::new(false),
            reads_since_armed: AtomicUsize::new(0),
            resumed: AtomicBool::new(false),
        });
        let repo = HookedRepo::wrap(
            harness.repo(),
            RepoHook::ArmOnFirstListDue(Arc::clone(&clock)),
        );

        let handle = harness.start_with(repo, Arc::clone(&clock) as Arc<dyn WallClock>);

        for id in [earlier, later] {
            harness.handed_off(&handle, id).await;
        }
        assert_eq!(
            (
                clock.resumed.load(Ordering::SeqCst),
                due_order(&harness.bus)
            ),
            (true, vec![earlier.get(), later.get()])
        );
    }
}

mod waiting_for_queue {
    use super::*;

    #[tokio::test]
    async fn runs_hand_off_in_due_order_once_queue_resumes() {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::PAUSED).await;
        let action = harness.action(|_| {}).await;
        let one_minute = Duration::from_secs(60);
        let later = harness.place(&overdue(action.id, one_minute)).await;
        let earlier = harness.place(&overdue(action.id, one_minute * 3)).await;
        let handle = harness.start(CatchUpSettle::immediately());
        waiting_for(&handle, &[later, earlier]).await;

        harness.set_mode(QueueMode::RUNNING).await;

        for id in [later, earlier] {
            harness.handed_off(&handle, id).await;
        }
        assert_eq!(
            due_order(&harness.bus),
            [earlier, later].map(ScheduledRunId::get)
        );
    }

    #[rstest]
    #[case::within_tolerance_on_resume(
        MIN_LATE_TOLERANCE,
        QueueMode::RUNNING,
        (ScheduledRunState::Dispatched, None)
    )]
    #[case::beyond_tolerance_while_still_refusing(
        MIN_LATE_TOLERANCE + ONE_SECOND,
        QueueMode::DRAINING,
        (ScheduledRunState::Skipped, Some(RunRefusal::Missed.code()))
    )]
    #[tokio::test]
    async fn skip_if_late_run_is_judged_against_tolerance_on_next_pass(
        #[case] waited: Duration,
        #[case] wake_mode: QueueMode,
        #[case] expected: (ScheduledRunState, Option<&'static str>),
    ) {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::PAUSED).await;
        let action = harness.action(|_| {}).await;
        let mut due_now = spec(action.id, fixed_now());
        due_now.missed_run_policy = MissedRunPolicy::SkipIfLateBy(MIN_LATE_TOLERANCE);
        let id = harness.place(&due_now).await;
        let clock = ShiftingClock::new();
        let handle = harness.start_with(harness.repo(), Arc::clone(&clock) as Arc<dyn WallClock>);
        waiting_for(&handle, &[id]).await;

        clock.advance(waited);
        harness.set_mode(wake_mode).await;

        let run = harness.handed_off(&handle, id).await;
        assert_eq!(outcome(&run), expected);
    }

    #[tokio::test]
    async fn run_late_once_run_reports_whole_wait_as_lateness() {
        let mut harness = Harness::new().await;
        harness.set_mode(QueueMode::PAUSED).await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let clock = ShiftingClock::new();
        let handle = harness.start_with(harness.repo(), Arc::clone(&clock) as Arc<dyn WallClock>);
        waiting_for(&handle, &[id]).await;
        let paused_for = MAX_LATE_TOLERANCE * 2;

        clock.advance(paused_for);
        harness.set_mode(QueueMode::RUNNING).await;

        let context = harness.next_run().await;
        let expected_late = i64::try_from((paused_for + FIVE_MINUTES).as_secs()).unwrap();
        assert_eq!(
            context
                .arg_stack_snapshot
                .get(SCHEDULED_LATE_SECONDS_VARIABLE),
            Some(&Variant::Int(expected_late))
        );
    }

    #[tokio::test]
    async fn run_fails_once_its_queue_is_removed() {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::PAUSED).await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let handle = harness.start(CatchUpSettle::immediately());
        waiting_for(&handle, &[id]).await;

        harness.queues.deregister(harness.queue_id).await.unwrap();

        let run = harness.handed_off(&handle, id).await;
        assert_eq!(
            outcome(&run),
            (
                ScheduledRunState::Failed,
                Some(RunRefusal::QueueNotFound.code())
            )
        );
    }

    #[tokio::test]
    async fn watch_lists_waiting_run() {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::PAUSED).await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let handle = harness.start(CatchUpSettle::immediately());
        let watch = handle.watch_waiting_for_queue();

        waiting_for(&handle, &[id]).await;

        assert_eq!(watch.current(), WaitingRuns::from([id]));
    }

    #[tokio::test]
    async fn watch_drops_dispatched_run() {
        let harness = Harness::new().await;
        harness.set_mode(QueueMode::PAUSED).await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let handle = harness.start(CatchUpSettle::immediately());
        let watch = handle.watch_waiting_for_queue();
        waiting_for(&handle, &[id]).await;

        harness.set_mode(QueueMode::RUNNING).await;
        harness.handed_off(&handle, id).await;

        assert_eq!(watch.current(), WaitingRuns::new());
    }

    #[tokio::test(start_paused = true)]
    async fn paused_queue_is_rechecked_no_faster_than_wall_clock_cadence() {
        let queue = Queue {
            id: QueueId::new(),
            name: "paused".to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::MIN,
        };
        let action = forge_test_support::sequential_action(
            ActionId::new(),
            "follow-up",
            queue.id,
            Vec::new(),
        );
        let mut actions = MockActionRepo::new();
        let listed = action.clone();
        actions
            .expect_list()
            .returning(move || Ok(vec![listed.clone()]));
        let mut triggers = MockTriggerInstanceRepo::new();
        triggers
            .expect_list_for_action()
            .returning(|_| Ok(Vec::new()));
        triggers
            .expect_instances_by_action()
            .returning(|| Ok(Default::default()));
        let catalog = Catalog::new(
            Arc::new(actions),
            Arc::new(triggers),
            CatalogRevision::new(),
        );
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let engine = spawn_action_engine(forge_engine::ActionEngineParts {
            bus: Arc::clone(&bus),
            catalog: Arc::clone(&catalog),
            actions: Arc::new(MockActionRepo::new()),
            history: Arc::new(MockHistoryRepo::new()),
            sub_action_registry: Arc::new(SubActionRegistry::new()),
            cancel_registry: Arc::new(ActionCancelRegistry::new()),
            date_names: forge_bus::DateNamesHandle::default(),
            config: forge_engine::EngineTunables::default(),
        });
        let queues = QueueScheduler::spawn(engine, Arc::clone(&bus), vec![queue.clone()]);
        queues.set_mode(queue.id, QueueMode::PAUSED).await.unwrap();
        let waiting = ScheduledRun {
            id: ScheduledRunId::new(1),
            spec: overdue(action.id, FIVE_MINUTES),
            state: ScheduledRunState::Pending,
            outcome_reason: None,
            resolved_at: None,
        };
        let watched = Duration::from_secs(10 * 60);
        let cadence_passes =
            usize::try_from(watched.as_secs() / WALL_CLOCK_RECHECK.as_secs()).unwrap() + 1;
        let reads = Arc::new(AtomicUsize::new(0));
        let (hot_tx, mut hot) = mpsc::unbounded_channel();
        let mut repo = MockScheduledRunRepo::new();
        repo.expect_next_due()
            .returning(|| Ok(Some(fixed_now() - FIVE_MINUTES)));
        repo.expect_fail_unreadable_due()
            .returning(|_, _| Ok(Vec::new()));
        let counted = Arc::clone(&reads);
        repo.expect_list_due().returning(move |_| {
            if counted.fetch_add(1, Ordering::SeqCst) >= cadence_passes * 4 {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = hot_tx.send(());
            }
            Ok(vec![waiting.clone()])
        });

        let _handle = spawn_scheduled_runs(ScheduledRunsParts {
            repo: Arc::new(repo),
            revision: CatalogRevision::new(),
            catalog,
            actions: Arc::new(MockActionRepo::new()),
            queues,
            bus,
            clock: Arc::new(FixedClock),
            catch_up: CatchUpSettle::immediately(),
        });
        tokio::select! {
            () = tokio::time::sleep(watched + WALL_CLOCK_RECHECK / 2) => {}
            _ = hot.recv() => {}
        }

        let observed = reads.load(Ordering::SeqCst);
        assert!((2..=cadence_passes).contains(&observed), "{observed} reads");
    }
}

mod stop {
    use super::*;

    async fn stopped_with_pending(
        harness: &Harness,
        action: &Action,
    ) -> (ScheduledRunsHandle, ScheduledRunId) {
        let pending = harness
            .place(&spec(action.id, fixed_now() + FIVE_MINUTES))
            .await;
        let handle = harness.start(CatchUpSettle::immediately());
        assert_eq!(
            handle.clone().stop(DEADLINE).await,
            forge_net::TaskShutdown::Drained
        );
        (handle, pending)
    }

    #[tokio::test]
    async fn schedule_reports_stopped_scheduler_once_stop_returns() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let (handle, _) = stopped_with_pending(&harness, &action).await;

        let refused = schedule_kind(&handle, request(action.id)).await;

        assert_eq!(refused, Err("scheduler_stopped"));
    }

    #[tokio::test]
    async fn run_now_reports_stopped_scheduler_once_stop_returns() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let (handle, pending) = stopped_with_pending(&harness, &action).await;

        let refused = handle
            .run_now(pending)
            .await
            .map(|_| ())
            .map_err(|error| error_kind(&error));

        assert_eq!(refused, Err("scheduler_stopped"));
    }

    #[tokio::test]
    async fn before_first_pass_leaves_overdue_run_pending() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;

        assert_eq!(
            harness
                .start(CatchUpSettle::immediately())
                .stop(DEADLINE)
                .await,
            forge_net::TaskShutdown::Drained
        );

        assert_eq!(harness.row(id).await.state, ScheduledRunState::Pending);
    }

    #[tokio::test]
    async fn during_hand_off_returns_only_after_run_is_dispatched() {
        let harness = Harness::new().await;
        let action = harness.action(|_| {}).await;
        let id = harness.place(&overdue(action.id, FIVE_MINUTES)).await;
        let (entered_tx, entered) = oneshot::channel();
        let release = Arc::new(Notify::new());
        let repo = HookedRepo::wrap(
            harness.repo(),
            RepoHook::HoldFirstClaim(HeldClaim {
                entered: Mutex::new(Some(entered_tx)),
                release: Arc::clone(&release),
            }),
        );
        let handle = harness.start_with(repo, Arc::new(FixedClock));
        timeout(DEADLINE, entered)
            .await
            .expect("the pass never reached the claim")
            .unwrap();
        let stopping = tokio::spawn(handle.stop(DEADLINE));
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
        let returned_while_held = stopping.is_finished();

        release.notify_one();

        timeout(DEADLINE, stopping)
            .await
            .expect("stop never returned")
            .unwrap();
        assert_eq!(
            (returned_while_held, harness.row(id).await.state),
            (false, ScheduledRunState::Dispatched)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn returns_without_waiting_for_next_due_time() {
        let mut repo = MockScheduledRunRepo::new();
        repo.expect_next_due()
            .returning(|| Ok(Some(fixed_now() + FIVE_MINUTES)));
        let handle = spawn_scheduled_runs(mock_parts(
            repo,
            CatalogRevision::new(),
            CatchUpSettle::immediately(),
        ));
        tokio::time::sleep(RUNTIME_IDLE_TICK).await;
        let asked = Instant::now();

        assert_eq!(
            handle.stop(DEADLINE).await,
            forge_net::TaskShutdown::Drained
        );

        assert_eq!(asked.elapsed(), Duration::ZERO);
    }
}
