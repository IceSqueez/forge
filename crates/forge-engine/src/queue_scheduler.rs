use crate::error::EngineError;
use forge_storage::RunRefusal;
use forge_types::{Action, ActionId, ArgStack, EventId, Queue, QueueId, RecoverMutex};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use forge_events::{ActionSkipped, Event, EventSource, TypedEvent};
use forge_net::{TaskOwner, TaskShutdown};
use forge_registry::CancelSignal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::futures::Notified;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tracing::{info, warn};

use crate::queue_depth::{DepthBoard, DepthCell, QueueDepthWatch, RunningAction};
use crate::run_watch::{RunEnd, RunWatch, WatchedRun, watch_run};
use crate::scheduled_runs::ScheduledOrigin;
use crate::{ActionEngineHandle, ExecutionRequest};
use forge_bus::EventBus;

pub const MAX_PENDING_PER_QUEUE: usize = 500;

const QUEUE_CLEARED_KIND: &str = "queue.cleared";

pub struct SchedulerRequest {
    pub queue_id: QueueId,
    pub action_id: ActionId,
    pub trigger_event_id: EventId,
    pub trigger_kind: Option<String>,
    pub manual_test: bool,
    pub initial_args: ArgStack,
    pub admission: QueueAdmission,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueAdmission {
    pub bypass_pause: bool,
    pub run_alongside: bool,
}

impl From<&Action> for QueueAdmission {
    fn from(action: &Action) -> Self {
        Self {
            bypass_pause: action.bypass_pause,
            run_alongside: action.concurrent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Gated,
    Alongside,
}

enum NextTask {
    Ready(QueueTask),
    Overcommitted,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MembershipOutcome {
    Applied,
    AlreadyRegistered,
    NotFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueProcessing {
    Running,
    Frozen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueIntake {
    Accept,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueMode {
    pub processing: QueueProcessing,
    pub intake: QueueIntake,
}

impl QueueMode {
    pub const RUNNING: Self = Self {
        processing: QueueProcessing::Running,
        intake: QueueIntake::Accept,
    };
    pub const DRAINING: Self = Self {
        processing: QueueProcessing::Running,
        intake: QueueIntake::Skip,
    };
    pub const HOLDING: Self = Self {
        processing: QueueProcessing::Frozen,
        intake: QueueIntake::Accept,
    };
    pub const PAUSED: Self = Self {
        processing: QueueProcessing::Frozen,
        intake: QueueIntake::Skip,
    };
    pub const ALL: [Self; 4] = [Self::RUNNING, Self::DRAINING, Self::HOLDING, Self::PAUSED];

    pub fn event_kind(self) -> &'static str {
        match (self.processing, self.intake) {
            (QueueProcessing::Running, QueueIntake::Accept) => "queue.resumed",
            (QueueProcessing::Running, QueueIntake::Skip) => "queue.draining",
            (QueueProcessing::Frozen, QueueIntake::Accept) => "queue.held",
            (QueueProcessing::Frozen, QueueIntake::Skip) => "queue.paused",
        }
    }

    fn intake_refusal(self, bypass_pause: bool) -> Option<RunRefusal> {
        if bypass_pause || self.intake == QueueIntake::Accept {
            return None;
        }
        Some(match self.processing {
            QueueProcessing::Running => RunRefusal::QueueDraining,
            QueueProcessing::Frozen => RunRefusal::QueuePaused,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueModeChanged {
    pub queue_id: QueueId,
    #[serde(default)]
    pub queue_name: String,
    #[serde(flatten)]
    pub mode: QueueMode,
}

impl QueueModeChanged {
    pub fn into_event(self) -> Event {
        let kind = self.mode.event_kind();
        let payload = serde_json::to_value(&self).unwrap_or_else(|error| {
            tracing::error!(
                kind,
                category = ?error.classify(),
                "event payload could not be encoded"
            );
            serde_json::Value::Null
        });
        Event::new(EventSource::Core, kind, payload)
    }

    pub fn from_event(event: &Event) -> Option<Self> {
        if !QueueMode::ALL
            .iter()
            .any(|mode| mode.event_kind() == event.kind)
        {
            return None;
        }
        match serde_json::from_value(event.payload.clone()) {
            Ok(changed) => Some(changed),
            Err(error) => {
                warn!(
                    kind = %event.kind,
                    event = %event.id,
                    category = ?error.classify(),
                    "event payload does not match its kind"
                );
                None
            }
        }
    }
}

impl Default for QueueMode {
    fn default() -> Self {
        Self::RUNNING
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueRuntimeState {
    pub mode: QueueMode,
    pub pending: usize,
    pub in_flight: usize,
    pub overflowed: u64,
}

#[derive(Clone)]
pub struct QueueSchedulerHandle {
    sender: mpsc::UnboundedSender<SchedulerCommand>,
    depths: DepthBoard,
    intake_changes: watch::Receiver<()>,
    tasks: TaskOwner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearMode {
    KeepCurrent,
    CancelCurrent,
}

enum SchedulerCommand {
    Enqueue(SchedulerRequest, Option<RunWatch>),
    Offer(SchedulerRequest, oneshot::Sender<Result<(), EngineError>>),
    Admit(
        SchedulerRequest,
        ScheduledOrigin,
        oneshot::Sender<Result<(), EngineError>>,
    ),
    IntakeRefusal(QueueId, bool, oneshot::Sender<Option<RunRefusal>>),
    SetMode(QueueId, QueueMode, oneshot::Sender<Result<(), EngineError>>),
    Clear(
        QueueId,
        ClearMode,
        oneshot::Sender<Result<usize, EngineError>>,
    ),
    Register(Queue, oneshot::Sender<MembershipOutcome>),
    Deregister(QueueId, oneshot::Sender<MembershipOutcome>),
    Reconfigure(Queue, oneshot::Sender<MembershipOutcome>),
    QueryStates(oneshot::Sender<HashMap<QueueId, QueueRuntimeState>>),
    Shutdown,
}

enum Arrival {
    Triggered(Option<RunWatch>),
    Scheduled(ScheduledOrigin),
}

struct QueueSlot {
    pending: PendingBuffer,
    processing: watch::Sender<QueueProcessing>,
    mode: QueueMode,
    overflowed: u64,
    name: String,
    gate: ConcurrencyGate,
    inflight: InflightTracker,
    depth: DepthCell,
}

#[derive(Clone)]
struct ConcurrencyGate {
    inner: Arc<GateInner>,
}

struct GateInner {
    state: Mutex<GateState>,
    freed: Notify,
}

struct GateState {
    limit: usize,
    outstanding: usize,
}

impl ConcurrencyGate {
    fn new(limit: usize) -> Self {
        Self {
            inner: Arc::new(GateInner {
                state: Mutex::new(GateState {
                    limit,
                    outstanding: 0,
                }),
                freed: Notify::new(),
            }),
        }
    }

    async fn acquire(&self) -> GatePermit {
        loop {
            let freed = self.inner.freed.notified();
            if self.take() {
                return GatePermit { gate: self.clone() };
            }
            freed.await;
        }
    }

    fn take(&self) -> bool {
        let mut state = self.lock();
        if state.outstanding >= state.limit {
            return false;
        }
        state.outstanding += 1;
        true
    }

    fn replace_limit(&self, limit: usize) -> usize {
        let previous = {
            let mut state = self.lock();
            std::mem::replace(&mut state.limit, limit)
        };
        if limit > previous {
            self.inner.freed.notify_one();
        }
        previous
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.inner.state.lock_recover()
    }
}

struct GatePermit {
    gate: ConcurrencyGate,
}

impl GatePermit {
    fn within_limit(&self) -> bool {
        let state = self.gate.lock();
        state.outstanding <= state.limit
    }
}

impl Drop for GatePermit {
    fn drop(&mut self) {
        {
            let mut state = self.gate.lock();
            state.outstanding = state.outstanding.saturating_sub(1);
        }
        self.gate.inner.freed.notify_one();
    }
}

#[derive(Clone)]
struct PendingBuffer {
    inner: Arc<PendingInner>,
}

struct PendingInner {
    tasks: Mutex<VecDeque<QueueTask>>,
    gated_arrived: Notify,
    alongside_arrived: Notify,
    depth: DepthCell,
}

impl PendingBuffer {
    fn new(depth: DepthCell) -> Self {
        Self {
            inner: Arc::new(PendingInner {
                tasks: Mutex::new(VecDeque::new()),
                gated_arrived: Notify::new(),
                alongside_arrived: Notify::new(),
                depth,
            }),
        }
    }

    fn push(&self, task: QueueTask) -> bool {
        let lane = task.lane();
        {
            let mut tasks = self.lock();
            if tasks.len() >= MAX_PENDING_PER_QUEUE {
                return false;
            }
            tasks.push_back(task);
            self.publish(tasks.len());
        }
        self.arrival(lane).notify_one();
        true
    }

    fn take_next(&self, lane: Lane, frozen: bool) -> Option<QueueTask> {
        let mut tasks = self.lock();
        let at = tasks
            .iter()
            .position(|task| task.lane() == lane && (!frozen || task.admission.bypass_pause))?;
        let taken = tasks.remove(at);
        self.publish(tasks.len());
        taken
    }

    fn clear(&self) -> usize {
        self.take_all().len()
    }

    fn take_all(&self) -> VecDeque<QueueTask> {
        let mut tasks = self.lock();
        let taken = std::mem::take(&mut *tasks);
        self.publish(0);
        taken
    }

    fn publish(&self, pending: usize) {
        self.inner.depth.update(|depth| depth.pending = pending);
    }

    fn len(&self) -> usize {
        self.lock().len()
    }

    fn arrived(&self, lane: Lane) -> Notified<'_> {
        self.arrival(lane).notified()
    }

    fn arrival(&self, lane: Lane) -> &Notify {
        match lane {
            Lane::Gated => &self.inner.gated_arrived,
            Lane::Alongside => &self.inner.alongside_arrived,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<QueueTask>> {
        self.inner.tasks.lock_recover()
    }
}

#[derive(Clone)]
struct InflightTracker {
    inner: Arc<Mutex<InflightInner>>,
    depth: DepthCell,
}

#[derive(Default)]
struct InflightInner {
    next_id: u64,
    runs: BTreeMap<u64, InflightRun>,
}

struct InflightRun {
    signal: CancelSignal,
    action: RunningAction,
}

impl InflightTracker {
    fn new(depth: DepthCell) -> Self {
        Self {
            inner: Arc::default(),
            depth,
        }
    }

    fn register(&self, signal: CancelSignal, action_id: ActionId) -> u64 {
        let mut inner = self.lock();
        let id = inner.next_id;
        inner.next_id = inner.next_id.wrapping_add(1);
        let action = RunningAction {
            action_id,
            started_at: Instant::now(),
        };
        inner.runs.insert(id, InflightRun { signal, action });
        self.publish(&inner);
        id
    }

    fn complete(&self, id: u64) {
        let mut inner = self.lock();
        inner.runs.remove(&id);
        self.publish(&inner);
    }

    fn publish(&self, inner: &InflightInner) {
        let running = inner.runs.values().map(|run| run.action).collect();
        self.depth.publish_running(running);
    }

    fn cancel_all(&self) {
        for run in std::mem::take(&mut self.lock().runs).into_values() {
            run.signal.cancel();
        }
    }

    fn len(&self) -> usize {
        self.lock().runs.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, InflightInner> {
        self.inner.lock_recover()
    }
}

struct QueueTask {
    action_id: ActionId,
    trigger_event_id: EventId,
    trigger_kind: Option<String>,
    manual_test: bool,
    origin: Option<ScheduledOrigin>,
    initial_args: ArgStack,
    admission: QueueAdmission,
    watch: Option<RunWatch>,
}

impl QueueTask {
    fn lane(&self) -> Lane {
        if self.admission.run_alongside {
            Lane::Alongside
        } else {
            Lane::Gated
        }
    }
}

impl QueueSchedulerHandle {
    pub fn dispatch(&self, req: SchedulerRequest) -> Result<(), EngineError> {
        self.sender
            .send(SchedulerCommand::Enqueue(req, None))
            .map_err(|_| EngineError::SchedulerChannelClosed)
    }

    pub fn dispatch_watched(&self, req: SchedulerRequest) -> Result<WatchedRun, EngineError> {
        let (watch, watched) = watch_run();
        self.sender
            .send(SchedulerCommand::Enqueue(req, Some(watch)))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        Ok(watched)
    }

    pub(crate) async fn offer(&self, req: SchedulerRequest) -> Result<(), EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::Offer(req, tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)?
    }

    pub(crate) async fn admit(
        &self,
        req: SchedulerRequest,
        origin: ScheduledOrigin,
    ) -> Result<(), EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::Admit(req, origin, tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)?
    }

    pub(crate) async fn intake_refusal(
        &self,
        queue_id: QueueId,
        bypass_pause: bool,
    ) -> Result<Option<RunRefusal>, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::IntakeRefusal(queue_id, bypass_pause, tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)
    }

    pub(crate) fn intake_changes(&self) -> watch::Receiver<()> {
        let mut changes = self.intake_changes.clone();
        changes.mark_unchanged();
        changes
    }

    pub async fn set_mode(&self, queue_id: QueueId, mode: QueueMode) -> Result<(), EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::SetMode(queue_id, mode, tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)?
    }

    pub async fn clear(&self, queue_id: QueueId, mode: ClearMode) -> Result<usize, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::Clear(queue_id, mode, tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)?
    }

    pub async fn register(&self, queue: Queue) -> Result<MembershipOutcome, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::Register(queue, tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)
    }

    pub async fn deregister(&self, queue_id: QueueId) -> Result<MembershipOutcome, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::Deregister(queue_id, tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)
    }

    pub async fn ensure_live(&self, queue: Queue) -> Result<MembershipOutcome, EngineError> {
        match self.register(queue.clone()).await? {
            MembershipOutcome::AlreadyRegistered => self.reconfigure(queue).await,
            outcome => Ok(outcome),
        }
    }

    pub async fn reconfigure(&self, queue: Queue) -> Result<MembershipOutcome, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::Reconfigure(queue, tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)
    }

    pub fn watch_depths(&self) -> QueueDepthWatch {
        self.depths.watch()
    }

    pub fn shutdown(&self) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the scheduler may already have stopped"
        )]
        let _ = self.sender.send(SchedulerCommand::Shutdown);
    }

    pub async fn stopped(&self, grace: Duration) -> TaskShutdown {
        self.shutdown();
        self.tasks.shutdown(grace).await
    }

    pub async fn queue_states(&self) -> Result<HashMap<QueueId, QueueRuntimeState>, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SchedulerCommand::QueryStates(tx))
            .map_err(|_| EngineError::SchedulerChannelClosed)?;
        rx.await.map_err(|_| EngineError::SchedulerChannelClosed)
    }
}

pub struct QueueScheduler;

pub struct QueueSchedulerStart {
    commands: mpsc::UnboundedReceiver<SchedulerCommand>,
    depths: DepthBoard,
    intake_tx: watch::Sender<()>,
    tasks: TaskOwner,
}

impl QueueSchedulerStart {
    pub fn start(self, engine: ActionEngineHandle, bus: Arc<EventBus>, initial_queues: Vec<Queue>) {
        let Self {
            commands,
            depths,
            intake_tx,
            tasks,
        } = self;
        let engine = Arc::new(engine);

        let mut slots: HashMap<QueueId, QueueSlot> = HashMap::with_capacity(initial_queues.len());
        for queue in initial_queues {
            let id = queue.id;
            let slot =
                QueueScheduler::make_queue_slot(queue, Arc::clone(&engine), &depths, &bus, &tasks);
            slots.insert(id, slot);
        }

        tasks.spawn(QueueScheduler::run_scheduler(
            commands,
            slots,
            bus,
            engine,
            depths,
            intake_tx,
            tasks.clone(),
        ));
    }
}

#[derive(Clone)]
struct Launcher {
    queue_id: QueueId,
    engine: Arc<ActionEngineHandle>,
    inflight: InflightTracker,
    bus: Arc<EventBus>,
    tasks: TaskOwner,
}

impl Launcher {
    fn launch(&self, task: QueueTask, permit: Option<GatePermit>) {
        let action_id = task.action_id;
        let trigger_event_id = task.trigger_event_id;
        let req = ExecutionRequest {
            action_id,
            trigger_event_id,
            trigger_kind: task.trigger_kind,
            manual_test: task.manual_test,
            initial_args: task.initial_args,
        };
        let origin = task.origin;
        let (cancel, report) = match task.watch {
            Some(RunWatch { cancel, report }) => (cancel, Some(report)),
            None => (CancelSignal::new(), None),
        };
        let id = self.inflight.register(cancel.clone(), action_id);
        let launcher = self.clone();
        self.tasks.spawn(async move {
            let (done_tx, done_rx) = oneshot::channel::<RunEnd>();
            let dispatched = match origin {
                Some(origin) => {
                    launcher
                        .engine
                        .dispatch_scheduled_tracked(req, origin, cancel, done_tx)
                        .await
                }
                None => launcher.engine.dispatch_tracked(req, cancel, done_tx).await,
            };
            let end = match dispatched {
                Ok(()) => done_rx.await.unwrap_or(RunEnd::NotStarted),
                Err(error) => {
                    warn!(action = %action_id, %error, "queued run could not reach the engine");
                    QueueScheduler::publish_skip(
                        &launcher.bus,
                        launcher.queue_id,
                        action_id,
                        trigger_event_id,
                        RunRefusal::EngineStopped,
                    );
                    RunEnd::NotStarted
                }
            };
            launcher.inflight.complete(id);
            drop(permit);
            if let Some(report) = report {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the watcher may stop waiting for the run"
                )]
                let _ = report.send(end);
            }
        });
    }
}

impl QueueScheduler {
    pub fn reserve() -> (QueueSchedulerHandle, QueueSchedulerStart) {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let depths = DepthBoard::new();
        let (intake_tx, intake_changes) = watch::channel(());
        let tasks = TaskOwner::new();
        let handle = QueueSchedulerHandle {
            sender: cmd_tx,
            depths: depths.clone(),
            intake_changes,
            tasks: tasks.clone(),
        };
        let start = QueueSchedulerStart {
            commands: cmd_rx,
            depths,
            intake_tx,
            tasks,
        };
        (handle, start)
    }

    pub fn spawn(
        engine: ActionEngineHandle,
        bus: Arc<EventBus>,
        initial_queues: Vec<Queue>,
    ) -> QueueSchedulerHandle {
        let (handle, start) = Self::reserve();
        start.start(engine, bus, initial_queues);
        handle
    }

    fn make_queue_slot(
        queue: Queue,
        engine: Arc<ActionEngineHandle>,
        depths: &DepthBoard,
        bus: &Arc<EventBus>,
        tasks: &TaskOwner,
    ) -> QueueSlot {
        let mode = QueueMode::default();
        let (processing_tx, processing_rx) = watch::channel(mode.processing);
        let depth = depths.register(queue.id);
        let inflight = InflightTracker::new(depth.clone());
        let pending = PendingBuffer::new(depth.clone());
        let gate = ConcurrencyGate::new(queue.concurrency.get() as usize);

        let launcher = Launcher {
            queue_id: queue.id,
            engine,
            inflight: inflight.clone(),
            bus: Arc::clone(bus),
            tasks: tasks.clone(),
        };
        tasks.spawn(Self::run_alongside(
            pending.clone(),
            processing_tx.subscribe(),
            launcher.clone(),
        ));
        tasks.spawn(Self::run_bounded(
            pending.clone(),
            processing_rx,
            launcher,
            gate.clone(),
        ));

        QueueSlot {
            pending,
            processing: processing_tx,
            mode,
            overflowed: 0,
            name: queue.name,
            gate,
            inflight,
            depth,
        }
    }

    async fn run_bounded(
        pending: PendingBuffer,
        mut processing: watch::Receiver<QueueProcessing>,
        launcher: Launcher,
        gate: ConcurrencyGate,
    ) {
        loop {
            let permit = gate.acquire().await;
            match Self::next_task(&pending, &mut processing, Lane::Gated, Some(&permit)).await {
                NextTask::Ready(task) => launcher.launch(task, Some(permit)),
                NextTask::Overcommitted => continue,
                NextTask::Closed => return,
            }
        }
    }

    async fn run_alongside(
        pending: PendingBuffer,
        mut processing: watch::Receiver<QueueProcessing>,
        launcher: Launcher,
    ) {
        loop {
            match Self::next_task(&pending, &mut processing, Lane::Alongside, None).await {
                NextTask::Ready(task) => launcher.launch(task, None),
                NextTask::Overcommitted => continue,
                NextTask::Closed => return,
            }
        }
    }

    async fn next_task(
        pending: &PendingBuffer,
        processing: &mut watch::Receiver<QueueProcessing>,
        lane: Lane,
        permit: Option<&GatePermit>,
    ) -> NextTask {
        loop {
            let arrived = pending.arrived(lane);
            let frozen = *processing.borrow_and_update() == QueueProcessing::Frozen;
            if permit.is_some_and(|permit| !permit.within_limit()) {
                return NextTask::Overcommitted;
            }
            if let Some(task) = pending.take_next(lane, frozen) {
                return NextTask::Ready(task);
            }

            tokio::select! {
                biased;
                changed = processing.changed() => {
                    if changed.is_err() {
                        return NextTask::Closed;
                    }
                }
                _ = arrived => {}
            }
        }
    }

    async fn run_scheduler(
        mut cmd_rx: mpsc::UnboundedReceiver<SchedulerCommand>,
        mut slots: HashMap<QueueId, QueueSlot>,
        bus: Arc<EventBus>,
        engine: Arc<ActionEngineHandle>,
        depths: DepthBoard,
        intake_changed: watch::Sender<()>,
        tasks: TaskOwner,
    ) {
        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                SchedulerCommand::Enqueue(req, watch) => {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "refusals are published as skip events inside enqueue"
                    )]
                    let _ = Self::enqueue(req, Arrival::Triggered(watch), &mut slots, &bus);
                }
                SchedulerCommand::Offer(req, reply) => {
                    let admitted = Self::enqueue(req, Arrival::Triggered(None), &mut slots, &bus)
                        .map_err(EngineError::QueueRefused);
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(admitted);
                }
                SchedulerCommand::Admit(req, origin, reply) => {
                    let admitted = Self::enqueue(req, Arrival::Scheduled(origin), &mut slots, &bus)
                        .map_err(EngineError::QueueRefused);
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(admitted);
                }
                SchedulerCommand::IntakeRefusal(queue_id, bypass_pause, reply) => {
                    let refusal = slots
                        .get(&queue_id)
                        .and_then(|slot| slot.mode.intake_refusal(bypass_pause));
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(refusal);
                }
                SchedulerCommand::SetMode(queue_id, mode, reply) => {
                    let r = Self::set_mode(&queue_id, mode, &mut slots, &bus);
                    if r.is_ok() {
                        intake_changed.send_replace(());
                    }
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(r);
                }
                SchedulerCommand::Clear(queue_id, mode, reply) => {
                    let r = Self::clear_queue(&slots, &queue_id, mode, &bus);
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(r);
                }
                SchedulerCommand::Register(queue, reply) => {
                    let outcome = if slots.contains_key(&queue.id) {
                        MembershipOutcome::AlreadyRegistered
                    } else {
                        let id = queue.id;
                        let slot = Self::make_queue_slot(
                            queue,
                            Arc::clone(&engine),
                            &depths,
                            &bus,
                            &tasks,
                        );
                        slots.insert(id, slot);
                        intake_changed.send_replace(());
                        MembershipOutcome::Applied
                    };
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(outcome);
                }
                SchedulerCommand::Deregister(queue_id, reply) => {
                    let outcome = match slots.remove(&queue_id) {
                        Some(slot) => {
                            for task in slot.pending.take_all() {
                                Self::publish_skip(
                                    &bus,
                                    queue_id,
                                    task.action_id,
                                    task.trigger_event_id,
                                    RunRefusal::QueueDeleted,
                                );
                            }
                            depths.deregister(&queue_id);
                            intake_changed.send_replace(());
                            MembershipOutcome::Applied
                        }
                        None => MembershipOutcome::NotFound,
                    };
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(outcome);
                }
                SchedulerCommand::Reconfigure(queue, reply) => {
                    let outcome = Self::reconfigure(queue, &mut slots);
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(outcome);
                }
                SchedulerCommand::QueryStates(reply) => {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the requester may stop waiting for the reply"
                    )]
                    let _ = reply.send(Self::queue_states(&slots));
                }
                SchedulerCommand::Shutdown => break,
            }
        }
    }

    fn enqueue(
        req: SchedulerRequest,
        arrival: Arrival,
        slots: &mut HashMap<QueueId, QueueSlot>,
        bus: &Arc<EventBus>,
    ) -> Result<(), RunRefusal> {
        let SchedulerRequest {
            queue_id,
            action_id,
            trigger_event_id,
            trigger_kind,
            manual_test,
            initial_args,
            admission,
        } = req;

        let Some(slot) = slots.get_mut(&queue_id) else {
            warn!(queue = %queue_id, "queue not found; run dropped");
            Self::publish_skip(
                bus,
                queue_id,
                action_id,
                trigger_event_id,
                RunRefusal::QueueNotFound,
            );
            return Err(RunRefusal::QueueNotFound);
        };

        let (origin, watch) = match arrival {
            Arrival::Triggered(watch) => {
                if let Some(reason) = slot.mode.intake_refusal(admission.bypass_pause) {
                    Self::publish_skip(bus, queue_id, action_id, trigger_event_id, reason);
                    return Err(reason);
                }
                (None, watch)
            }
            Arrival::Scheduled(origin) => (Some(origin), None),
        };

        let accepted = slot.pending.push(QueueTask {
            action_id,
            trigger_event_id,
            trigger_kind,
            manual_test,
            origin,
            initial_args,
            admission,
            watch,
        });

        if accepted {
            return Ok(());
        }
        slot.overflowed = slot.overflowed.saturating_add(1);
        let overflowed = slot.overflowed;
        slot.depth.update(|depth| depth.overflowed = overflowed);
        Self::publish_skip(
            bus,
            queue_id,
            action_id,
            trigger_event_id,
            RunRefusal::QueueOverflow,
        );
        Err(RunRefusal::QueueOverflow)
    }

    fn publish_skip(
        bus: &EventBus,
        queue_id: QueueId,
        action_id: ActionId,
        trigger_event_id: EventId,
        reason: RunRefusal,
    ) {
        bus.publish(
            ActionSkipped {
                action_id,
                reason: reason.code().to_owned(),
                queue_id,
            }
            .into_event(EventSource::Core, Some(trigger_event_id)),
        );
    }

    fn queue_states(slots: &HashMap<QueueId, QueueSlot>) -> HashMap<QueueId, QueueRuntimeState> {
        slots
            .iter()
            .map(|(id, slot)| {
                (
                    *id,
                    QueueRuntimeState {
                        mode: slot.mode,
                        pending: slot.pending.len(),
                        in_flight: slot.inflight.len(),
                        overflowed: slot.overflowed,
                    },
                )
            })
            .collect()
    }

    fn set_mode(
        queue_id: &QueueId,
        mode: QueueMode,
        slots: &mut HashMap<QueueId, QueueSlot>,
        bus: &Arc<EventBus>,
    ) -> Result<(), EngineError> {
        let slot = slots
            .get_mut(queue_id)
            .ok_or(EngineError::QueueNotFound(*queue_id))?;

        if slot.mode == mode {
            return Ok(());
        }

        slot.mode = mode;
        slot.overflowed = 0;
        slot.depth.update(|depth| depth.overflowed = 0);
        slot.processing.send_replace(mode.processing);

        bus.publish(
            QueueModeChanged {
                queue_id: *queue_id,
                queue_name: slot.name.clone(),
                mode,
            }
            .into_event(),
        );

        Ok(())
    }

    fn reconfigure(queue: Queue, slots: &mut HashMap<QueueId, QueueSlot>) -> MembershipOutcome {
        let Some(slot) = slots.get_mut(&queue.id) else {
            return MembershipOutcome::NotFound;
        };

        let limit = queue.concurrency.get() as usize;
        let previous = slot.gate.replace_limit(limit);
        if previous != limit {
            info!(
                queue = %queue.name,
                previous,
                limit,
                in_flight = slot.inflight.len(),
                "queue concurrency changed"
            );
        }
        slot.name = queue.name;

        MembershipOutcome::Applied
    }

    fn clear_queue(
        slots: &HashMap<QueueId, QueueSlot>,
        queue_id: &QueueId,
        mode: ClearMode,
        bus: &Arc<EventBus>,
    ) -> Result<usize, EngineError> {
        let slot = slots
            .get(queue_id)
            .ok_or(EngineError::QueueNotFound(*queue_id))?;

        if mode == ClearMode::CancelCurrent {
            slot.inflight.cancel_all();
        }
        let dropped = slot.pending.clear();

        bus.publish(Event::new(
            EventSource::Core,
            QUEUE_CLEARED_KIND,
            json!({
                "queue_id": queue_id.to_string(),
                "queue_name": slot.name,
                "keep_current": mode == ClearMode::KeepCurrent,
            }),
        ));

        Ok(dropped)
    }
}
