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
use crate::scheduled_origin::ScheduledOrigin;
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use crate::test_support::{Sandboxed, sandboxed_backend};
    use forge_registry::SubActionRegistry;
    use forge_storage::DataProvider;
    use forge_types::{Action, ActionId, EventId, Queue, QueueId, SubActionStep};

    use rstest::rstest;

    use super::*;
    use crate::spawn_action_engine;
    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_events::EventSubscription;

    async fn make_dp() -> Sandboxed<Arc<dyn DataProvider>> {
        sandboxed_backend()
            .await
            .map(|backend| Arc::new(backend) as Arc<dyn DataProvider>)
    }

    async fn seed(dp: &Arc<dyn DataProvider>, queue: &Queue, action: &Action) {
        dp.queue_repo().save(queue).await.unwrap();
        dp.action_repo().save(action).await.unwrap();
    }

    fn log_action(id: ActionId, queue_id: QueueId) -> Action {
        Action {
            id,
            name: "test".to_string(),
            group: None,
            queue_id,
            enabled: true,
            concurrent: false,
            bypass_pause: false,
            execution_mode: forge_types::ExecutionMode::Sequential,
            description: None,
            sub_actions: vec![SubActionStep {
                kind_id: "core.log.write".to_owned(),
                config: std::collections::BTreeMap::new(),
                enabled: true,
                continue_on_error: false,
                condition: None,
                label: None,
            }],
        }
    }

    fn nonblocking(id: QueueId) -> Queue {
        Queue {
            id,
            name: "default".to_string(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::new(8).unwrap(),
        }
    }

    fn blocking_q(id: QueueId) -> Queue {
        Queue {
            id,
            name: "serial".to_string(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::MIN,
        }
    }

    const HANG_GUARD: Duration = Duration::from_secs(30);

    const BYPASS_PAUSE: QueueAdmission = QueueAdmission {
        bypass_pause: true,
        run_alongside: false,
    };

    const ALONGSIDE: QueueAdmission = QueueAdmission {
        bypass_pause: false,
        run_alongside: true,
    };

    async fn events_until(
        sub: &mut EventSubscription,
        done: impl Fn(&[Event]) -> bool,
    ) -> Option<Vec<Event>> {
        let mut seen = Vec::new();
        tokio::time::timeout(HANG_GUARD, async {
            while !done(&seen) {
                match sub.recv().await {
                    Ok(ev) => seen.push(ev),
                    Err(forge_events::EventsError::LaggingReceiver) => {}
                    Err(e) => panic!("bus failed: {e:?}"),
                }
            }
        })
        .await
        .ok()
        .map(|()| seen)
    }

    fn has(events: &[Event], kind: &str, action_id: ActionId) -> bool {
        ids_of(events, kind).contains(&action_id.to_string())
    }

    fn buffered(sub: &mut EventSubscription) -> Vec<Event> {
        let mut seen = Vec::new();
        while let Ok(Some(ev)) = sub.try_recv() {
            seen.push(ev);
        }
        seen
    }

    struct HeldRunner {
        release: Arc<tokio::sync::Semaphore>,
        cancelled: tokio::sync::mpsc::UnboundedSender<()>,
    }

    impl forge_registry::StepCatalogEntry for HeldRunner {
        fn category(&self) -> forge_registry::SubActionCategory {
            forge_registry::SubActionCategory::Util
        }
        fn label(&self) -> &str {
            ""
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

    #[async_trait::async_trait]
    impl forge_registry::SubActionRunner for HeldRunner {
        fn id(&self) -> &str {
            "test.held"
        }
        fn default_config(&self) -> forge_types::SubActionConfig {
            forge_types::SubActionConfig::new()
        }
        fn config_fields(&self) -> Vec<forge_registry::FormField> {
            Vec::new()
        }
        fn validate_config(
            &self,
            _: &forge_types::SubActionConfig,
        ) -> Result<(), forge_registry::RegistryError> {
            Ok(())
        }
        async fn execute(
            &self,
            _: &forge_types::SubActionConfig,
            ctx: &forge_registry::RunContext<'_>,
        ) -> (forge_types::SubActionTelemetry, Option<ArgStack>) {
            tokio::select! {
                () = ctx.cancel.cancelled() => {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the receiver may already be gone"
                    )]
                    let _ = self.cancelled.send(());
                }
                permit = self.release.acquire() => {
                    permit.expect("the test never closes the semaphore").forget();
                }
            }
            (
                forge_types::SubActionTelemetry {
                    args_in: std::collections::BTreeMap::new(),
                    produced: std::collections::BTreeMap::new(),
                    position: forge_types::StepPosition::TopLevel(ctx.index),
                    kind: "test.held".to_owned(),
                    started_at: time::OffsetDateTime::now_utc(),
                    duration_ms: 0,
                    outcome: forge_types::SubActionOutcome::Success,
                },
                None,
            )
        }
    }

    struct Held {
        release: Arc<tokio::sync::Semaphore>,
        cancelled: tokio::sync::mpsc::UnboundedReceiver<()>,
    }

    impl Held {
        fn release_one(&self) {
            self.release.add_permits(1);
        }

        async fn saw_cancelled_run(&mut self) -> bool {
            tokio::time::timeout(HANG_GUARD, self.cancelled.recv())
                .await
                .is_ok_and(|ended| ended.is_some())
        }
    }

    fn held_registry() -> (Arc<SubActionRegistry>, Held) {
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let (cancelled_tx, cancelled) = tokio::sync::mpsc::unbounded_channel();
        let mut reg = SubActionRegistry::new();
        reg.register(Box::new(HeldRunner {
            release: Arc::clone(&release),
            cancelled: cancelled_tx,
        }))
        .unwrap();
        (Arc::new(reg), Held { release, cancelled })
    }

    fn held_action(id: ActionId, queue_id: QueueId, held: bool) -> Action {
        let mut action = log_action(id, queue_id);
        if held {
            action.sub_actions[0].kind_id = "test.held".to_owned();
        }
        action
    }

    fn spawn_sched(
        dp: &Arc<dyn DataProvider>,
        bus: &Arc<EventBus>,
        registry: Arc<SubActionRegistry>,
        queues: Vec<Queue>,
    ) -> QueueSchedulerHandle {
        let engine = spawn_action_engine(crate::ActionEngineParts {
            bus: Arc::clone(bus),
            catalog: crate::Catalog::new(
                dp.action_repo(),
                dp.trigger_instance_repo(),
                dp.catalog_revision(),
            ),
            actions: dp.action_repo(),
            history: dp.history_repo(),
            sub_action_registry: registry,
            cancel_registry: Arc::new(crate::action_cancel::ActionCancelRegistry::new()),
            date_names: forge_bus::DateNamesHandle::default(),
            config: crate::EngineTunables::default(),
        });
        QueueScheduler::spawn(engine, Arc::clone(bus), queues)
    }

    async fn next_queue_event(sub: &mut EventSubscription) -> Option<String> {
        tokio::time::timeout(HANG_GUARD, async {
            loop {
                match sub.recv().await {
                    Ok(ev) if ev.kind.starts_with("queue.") => return Some(ev.kind),
                    Ok(_) => {}
                    Err(_) => return None,
                }
            }
        })
        .await
        .ok()
        .flatten()
    }

    fn ids_of(events: &[Event], kind: &str) -> Vec<String> {
        events
            .iter()
            .filter(|ev| ev.kind == kind)
            .filter_map(action_id_of)
            .collect()
    }

    fn skip_reasons(events: &[Event]) -> Vec<&str> {
        events
            .iter()
            .filter(|ev| ev.kind == "action.skipped")
            .filter_map(|ev| ev.payload.get("reason").and_then(|v| v.as_str()))
            .collect()
    }

    async fn collect_event(sub: &mut EventSubscription, target_kind: &str) -> Option<Event> {
        events_until(sub, |seen| {
            seen.last().is_some_and(|ev| ev.kind == target_kind)
        })
        .await
        .and_then(|mut seen| seen.pop())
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

    fn action_id_of(ev: &Event) -> Option<String> {
        ev.payload
            .get("action_id")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
    }

    async fn await_action_start(sub: &mut EventSubscription, action_id: ActionId) -> bool {
        events_until(sub, |seen| has(seen, "action.start", action_id))
            .await
            .is_some()
    }

    async fn events_until_done(
        sub: &mut EventSubscription,
        action_id: ActionId,
    ) -> Option<Vec<Event>> {
        events_until(sub, |seen| has(seen, "action.done", action_id)).await
    }

    async fn await_queue_event(sub: &mut EventSubscription, kind: &str, queue_id: QueueId) -> bool {
        let target = queue_id.to_string();
        events_until(sub, |seen| {
            seen.iter().any(|ev| {
                ev.kind == kind
                    && ev.payload.get("queue_id").and_then(|v| v.as_str()) == Some(target.as_str())
            })
        })
        .await
        .is_some()
    }

    async fn serial_queue_with_held(
        actions: &[(ActionId, bool)],
        q_id: QueueId,
    ) -> (
        Sandboxed<Arc<dyn DataProvider>>,
        Arc<EventBus>,
        QueueSchedulerHandle,
        Held,
    ) {
        let dp = make_dp().await;
        dp.queue_repo().save(&blocking_q(q_id)).await.unwrap();
        for (id, held) in actions {
            dp.action_repo()
                .save(&held_action(*id, q_id, *held))
                .await
                .unwrap();
        }
        let (registry, held) = held_registry();
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let sched = spawn_sched(&dp, &bus, registry, vec![blocking_q(q_id)]);
        (dp, bus, sched, held)
    }

    async fn settles_at(
        sched: &QueueSchedulerHandle,
        q_id: QueueId,
        expected: crate::QueueDepth,
    ) -> Option<crate::QueueDepth> {
        settled_depth(&mut sched.watch_depths(), q_id, expected).await
    }

    async fn frozen_queue_filled_to_cap() -> (QueueId, Arc<EventBus>, QueueSchedulerHandle) {
        let dp = make_dp().await;
        let q_id = QueueId::new();
        let a_id = ActionId::new();
        dp.queue_repo().save(&nonblocking(q_id)).await.unwrap();
        dp.action_repo()
            .save(&log_action(a_id, q_id))
            .await
            .unwrap();

        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let sched = spawn_sched(
            &dp,
            &bus,
            Arc::new(SubActionRegistry::new()),
            vec![nonblocking(q_id)],
        );
        sched.set_mode(q_id, QueueMode::HOLDING).await.unwrap();
        for _ in 0..MAX_PENDING_PER_QUEUE {
            sched.dispatch(req(q_id, a_id)).unwrap();
        }
        (q_id, bus, sched)
    }

    fn outstanding(gate: &ConcurrencyGate) -> usize {
        gate.lock().outstanding
    }

    async fn await_depths(
        watch: &mut QueueDepthWatch,
        settled: impl Fn(&crate::QueueDepths) -> bool,
    ) -> crate::QueueDepths {
        let mut depths = watch.current();
        while !settled(&depths) {
            match tokio::time::timeout(HANG_GUARD, watch.changed()).await {
                Ok(Some(next)) => depths = next,
                _ => break,
            }
        }
        depths
    }

    async fn settled_depth(
        watch: &mut QueueDepthWatch,
        q_id: QueueId,
        expected: crate::QueueDepth,
    ) -> Option<crate::QueueDepth> {
        await_depths(watch, |depths| depths.get(&q_id) == Some(&expected))
            .await
            .get(&q_id)
            .copied()
    }

    fn depth(pending: usize, in_flight: usize, overflowed: u64) -> crate::QueueDepth {
        crate::QueueDepth {
            pending,
            in_flight,
            overflowed,
        }
    }

    async fn held_log_queues(
        q_ids: &[QueueId],
        a_id: ActionId,
    ) -> (Sandboxed<Arc<dyn DataProvider>>, QueueSchedulerHandle) {
        let dp = make_dp().await;
        for q_id in q_ids {
            seed(&dp, &nonblocking(*q_id), &log_action(a_id, *q_id)).await;
        }
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let queues = q_ids.iter().map(|q_id| nonblocking(*q_id)).collect();
        let sched = spawn_sched(&dp, &bus, Arc::new(SubActionRegistry::new()), queues);
        for q_id in q_ids {
            sched.set_mode(*q_id, QueueMode::HOLDING).await.unwrap();
        }
        (dp, sched)
    }

    fn task(admission: QueueAdmission) -> (ActionId, QueueTask) {
        let action_id = ActionId::new();
        let task = QueueTask {
            action_id,
            trigger_event_id: EventId::new(),
            trigger_kind: None,
            manual_test: false,
            origin: None,
            initial_args: ArgStack::new(),
            admission,
            watch: None,
        };
        (action_id, task)
    }

    fn buffer_of(admissions: &[QueueAdmission]) -> (PendingBuffer, Vec<ActionId>) {
        let buffer = PendingBuffer::new(DepthBoard::new().register(QueueId::new()));
        let ids = admissions
            .iter()
            .map(|admission| {
                let (id, task) = task(*admission);
                assert!(buffer.push(task));
                id
            })
            .collect();
        (buffer, ids)
    }

    fn drain_lane(buffer: &PendingBuffer, lane: Lane, frozen: bool) -> Vec<ActionId> {
        std::iter::from_fn(|| buffer.take_next(lane, frozen))
            .map(|task| task.action_id)
            .collect()
    }

    const BYPASS_ALONGSIDE: QueueAdmission = QueueAdmission {
        bypass_pause: true,
        run_alongside: true,
    };

    fn tracked(id: QueueId) -> (crate::queue_depth::DepthBoard, InflightTracker) {
        let board = crate::queue_depth::DepthBoard::new();
        let tracker = InflightTracker::new(board.register(id));
        (board, tracker)
    }

    fn running_ids(board: &crate::queue_depth::DepthBoard, id: QueueId) -> Vec<ActionId> {
        board
            .watch()
            .running()
            .get(&id)
            .map(|runs| runs.iter().map(|run| run.action_id).collect())
            .unwrap_or_default()
    }

    fn default_bus() -> Arc<EventBus> {
        EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        )
    }

    struct LogRig {
        dp: Sandboxed<Arc<dyn DataProvider>>,
        bus: Arc<EventBus>,
        sched: QueueSchedulerHandle,
        q_id: QueueId,
        a_id: ActionId,
    }

    async fn log_rig(queue: fn(QueueId) -> Queue) -> LogRig {
        let dp = make_dp().await;
        let q_id = QueueId::new();
        let a_id = ActionId::new();
        seed(&dp, &queue(q_id), &log_action(a_id, q_id)).await;
        let bus = default_bus();
        let sched = spawn_sched(
            &dp,
            &bus,
            Arc::new(SubActionRegistry::new()),
            vec![queue(q_id)],
        );
        LogRig {
            dp,
            bus,
            sched,
            q_id,
            a_id,
        }
    }

    async fn empty_sched() -> (Sandboxed<Arc<dyn DataProvider>>, QueueSchedulerHandle) {
        let dp = make_dp().await;
        let sched = spawn_sched(
            &dp,
            &default_bus(),
            Arc::new(SubActionRegistry::new()),
            vec![],
        );
        (dp, sched)
    }

    mod dispatch {
        use super::*;

        #[tokio::test]
        async fn concurrent_queue_runs_request() {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();

            rig.sched.dispatch(req(rig.q_id, rig.a_id)).unwrap();

            assert!(collect_event(&mut sub, "action.done").await.is_some());
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn serial_queue_runs_every_request() {
            let rig = log_rig(blocking_q).await;
            let mut sub = rig.bus.subscribe();

            for _ in 0..3 {
                rig.sched.dispatch(req(rig.q_id, rig.a_id)).unwrap();
            }

            let dones = |seen: &[Event]| seen.iter().filter(|ev| ev.kind == "action.done").count();
            assert!(
                events_until(&mut sub, |seen| dones(seen) == 3)
                    .await
                    .is_some()
            );
            rig.sched.shutdown();
        }

        async fn unknown_queue_skip() -> (Option<Event>, EventId) {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();
            let trigger = EventId::new();

            rig.sched
                .dispatch(SchedulerRequest {
                    trigger_event_id: trigger,
                    ..req(QueueId::new(), rig.a_id)
                })
                .unwrap();

            let skipped = collect_event(&mut sub, "action.skipped").await;
            rig.sched.shutdown();
            (skipped, trigger)
        }

        #[tokio::test]
        async fn unknown_queue_skips_with_queue_not_found() {
            let (skipped, _) = unknown_queue_skip().await;

            assert_eq!(
                skipped.unwrap().payload["reason"].as_str(),
                Some("queue_not_found")
            );
        }

        #[tokio::test]
        async fn unknown_queue_skip_links_triggering_event() {
            let (skipped, trigger) = unknown_queue_skip().await;

            assert_eq!(skipped.unwrap().caused_by, Some(trigger));
        }
    }

    mod pause {
        use super::*;

        async fn paused_skip() -> (Option<Event>, EventId) {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();
            rig.sched
                .set_mode(rig.q_id, QueueMode::PAUSED)
                .await
                .unwrap();
            let trigger = EventId::new();

            rig.sched
                .dispatch(SchedulerRequest {
                    trigger_event_id: trigger,
                    ..req(rig.q_id, rig.a_id)
                })
                .unwrap();

            let skipped = collect_event(&mut sub, "action.skipped").await;
            rig.sched.shutdown();
            (skipped, trigger)
        }

        #[tokio::test]
        async fn refuses_dispatch_with_queue_paused() {
            let (skipped, _) = paused_skip().await;

            assert_eq!(
                skipped.unwrap().payload["reason"].as_str(),
                Some("queue_paused")
            );
        }

        #[tokio::test]
        async fn refusal_links_triggering_event() {
            let (skipped, trigger) = paused_skip().await;

            assert_eq!(skipped.unwrap().caused_by, Some(trigger));
        }

        #[tokio::test]
        async fn refused_run_never_executes_after_resume() {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();
            let fence = ActionId::new();
            rig.dp
                .action_repo()
                .save(&log_action(fence, rig.q_id))
                .await
                .unwrap();
            rig.sched
                .set_mode(rig.q_id, QueueMode::PAUSED)
                .await
                .unwrap();
            rig.sched.dispatch(req(rig.q_id, rig.a_id)).unwrap();

            rig.sched
                .set_mode(rig.q_id, QueueMode::RUNNING)
                .await
                .unwrap();
            rig.sched.dispatch(req(rig.q_id, fence)).unwrap();

            let first_done = collect_event(&mut sub, "action.done").await.unwrap();
            assert_eq!(action_id_of(&first_done), Some(fence.to_string()));
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn bypass_pause_run_executes_through_paused_queue() {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();
            rig.sched
                .set_mode(rig.q_id, QueueMode::PAUSED)
                .await
                .unwrap();

            rig.sched
                .dispatch(SchedulerRequest {
                    admission: BYPASS_PAUSE,
                    ..req(rig.q_id, rig.a_id)
                })
                .unwrap();

            assert!(collect_event(&mut sub, "action.done").await.is_some());
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn withholds_buffered_work() {
            let q_id = QueueId::new();
            let (a, b) = (ActionId::new(), ActionId::new());
            let (_dp, bus, sched, held) =
                serial_queue_with_held(&[(a, true), (b, false)], q_id).await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, a)).unwrap();
            assert!(await_action_start(&mut sub, a).await);
            sched.dispatch(req(q_id, b)).unwrap();

            sched.set_mode(q_id, QueueMode::PAUSED).await.unwrap();
            held.release_one();

            let mut while_paused = events_until_done(&mut sub, a).await.unwrap_or_default();
            let settled = settles_at(&sched, q_id, depth(1, 0, 0)).await;
            while_paused.extend(buffered(&mut sub));
            assert_eq!(
                (settled, has(&while_paused, "action.start", b)),
                (Some(depth(1, 0, 0)), false)
            );
            sched.shutdown();
        }
    }

    mod set_mode {
        use super::*;

        #[rstest]
        #[case::draining(QueueMode::RUNNING, QueueMode::DRAINING, "queue.draining")]
        #[case::holding(QueueMode::RUNNING, QueueMode::HOLDING, "queue.held")]
        #[case::paused(QueueMode::RUNNING, QueueMode::PAUSED, "queue.paused")]
        #[case::resumed(QueueMode::PAUSED, QueueMode::RUNNING, "queue.resumed")]
        #[tokio::test]
        async fn publishes_kind_of_new_mode(
            #[case] from: QueueMode,
            #[case] to: QueueMode,
            #[case] kind: &str,
        ) {
            let rig = log_rig(nonblocking).await;
            rig.sched.set_mode(rig.q_id, from).await.unwrap();
            let mut sub = rig.bus.subscribe();

            rig.sched.set_mode(rig.q_id, to).await.unwrap();

            assert_eq!(next_queue_event(&mut sub).await.as_deref(), Some(kind));
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn re_applying_current_mode_publishes_nothing() {
            let rig = log_rig(nonblocking).await;
            rig.sched
                .set_mode(rig.q_id, QueueMode::PAUSED)
                .await
                .unwrap();
            let mut sub = rig.bus.subscribe();

            rig.sched
                .set_mode(rig.q_id, QueueMode::PAUSED)
                .await
                .unwrap();
            rig.sched
                .set_mode(rig.q_id, QueueMode::RUNNING)
                .await
                .unwrap();

            assert_eq!(
                next_queue_event(&mut sub).await.as_deref(),
                Some("queue.resumed")
            );
            rig.sched.shutdown();
        }
    }

    mod register {
        use super::*;

        async fn registered_late() -> (LogRig, MembershipOutcome) {
            let dp = make_dp().await;
            let q_id = QueueId::new();
            let a_id = ActionId::new();
            seed(&dp, &nonblocking(q_id), &log_action(a_id, q_id)).await;
            let bus = default_bus();
            let sched = spawn_sched(&dp, &bus, Arc::new(SubActionRegistry::new()), vec![]);
            let outcome = sched.register(nonblocking(q_id)).await.unwrap();
            (
                LogRig {
                    dp,
                    bus,
                    sched,
                    q_id,
                    a_id,
                },
                outcome,
            )
        }

        #[tokio::test]
        async fn new_queue_returns_applied() {
            let (rig, outcome) = registered_late().await;

            assert_eq!(outcome, MembershipOutcome::Applied);
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn new_queue_runs_dispatch() {
            let (rig, _) = registered_late().await;
            let mut sub = rig.bus.subscribe();

            rig.sched.dispatch(req(rig.q_id, rig.a_id)).unwrap();

            assert!(collect_event(&mut sub, "action.done").await.is_some());
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn existing_queue_returns_already_registered() {
            let rig = log_rig(nonblocking).await;

            let outcome = rig.sched.register(nonblocking(rig.q_id)).await.unwrap();

            assert_eq!(outcome, MembershipOutcome::AlreadyRegistered);
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn existing_queue_keeps_pause() {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();
            rig.sched
                .set_mode(rig.q_id, QueueMode::PAUSED)
                .await
                .unwrap();

            rig.sched.register(nonblocking(rig.q_id)).await.unwrap();
            rig.sched.dispatch(req(rig.q_id, rig.a_id)).unwrap();

            let skipped = collect_event(&mut sub, "action.skipped").await.unwrap();
            assert_eq!(skipped.payload["reason"].as_str(), Some("queue_paused"));
            rig.sched.shutdown();
        }
    }

    mod deregister {
        use super::*;

        #[tokio::test]
        async fn existing_queue_returns_applied() {
            let rig = log_rig(nonblocking).await;

            let outcome = rig.sched.deregister(rig.q_id).await.unwrap();

            assert_eq!(outcome, MembershipOutcome::Applied);
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn skips_later_dispatch() {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();
            rig.sched.deregister(rig.q_id).await.unwrap();

            rig.sched.dispatch(req(rig.q_id, rig.a_id)).unwrap();

            assert!(collect_event(&mut sub, "action.skipped").await.is_some());
            rig.sched.shutdown();
        }

        #[rstest]
        #[case::running(QueueMode::RUNNING)]
        #[case::holding(QueueMode::HOLDING)]
        #[tokio::test]
        async fn skips_buffered_work_as_queue_deleted(#[case] mode: QueueMode) {
            let q_id = QueueId::new();
            let (running, waiting) = (ActionId::new(), ActionId::new());
            let (_dp, bus, sched, held) =
                serial_queue_with_held(&[(running, true), (waiting, false)], q_id).await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, running)).unwrap();
            assert!(await_action_start(&mut sub, running).await);
            sched.dispatch(req(q_id, waiting)).unwrap();
            sched.set_mode(q_id, mode).await.unwrap();

            sched.deregister(q_id).await.unwrap();
            held.release_one();

            let seen = events_until_done(&mut sub, running).await.unwrap();
            assert_eq!(
                (
                    skip_reasons(&seen),
                    ids_of(&seen, "action.skipped"),
                    has(&seen, "action.start", waiting),
                ),
                (
                    vec![RunRefusal::QueueDeleted.code()],
                    vec![waiting.to_string()],
                    false
                )
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn lets_running_task_finish() {
            let q_id = QueueId::new();
            let running = ActionId::new();
            let (_dp, bus, sched, held) = serial_queue_with_held(&[(running, true)], q_id).await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, running)).unwrap();
            assert!(await_action_start(&mut sub, running).await);

            sched.deregister(q_id).await.unwrap();
            held.release_one();

            assert!(events_until_done(&mut sub, running).await.is_some());
            sched.shutdown();
        }

        #[tokio::test]
        async fn unknown_queue_returns_not_found() {
            let (_dp, sched) = empty_sched().await;

            let outcome = sched.deregister(QueueId::new()).await.unwrap();

            assert_eq!(outcome, MembershipOutcome::NotFound);
            sched.shutdown();
        }
    }

    mod ensure_live {
        use super::*;

        #[tokio::test]
        async fn adds_queue_scheduler_does_not_hold() {
            let (_dp, sched) = empty_sched().await;
            let q_id = QueueId::new();

            let outcome = sched.ensure_live(nonblocking(q_id)).await.unwrap();

            assert_eq!(
                (
                    outcome,
                    sched.queue_states().await.unwrap().contains_key(&q_id)
                ),
                (MembershipOutcome::Applied, true)
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn applies_new_settings_to_running_queue() {
            let q_id = QueueId::new();
            let (a, b) = (ActionId::new(), ActionId::new());
            let (_dp, _bus, sched, _held) =
                serial_queue_with_held(&[(a, true), (b, true)], q_id).await;

            let outcome = sched.ensure_live(nonblocking(q_id)).await.unwrap();
            sched.dispatch(req(q_id, a)).unwrap();
            sched.dispatch(req(q_id, b)).unwrap();

            assert_eq!(
                (outcome, settles_at(&sched, q_id, depth(0, 2, 0)).await),
                (MembershipOutcome::Applied, Some(depth(0, 2, 0)))
            );
            sched.shutdown();
        }
    }

    mod reconfigure {
        use super::*;

        #[tokio::test]
        async fn concurrency_flip_keeps_accepting_work() {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();

            let outcome = rig.sched.reconfigure(blocking_q(rig.q_id)).await.unwrap();
            rig.sched.dispatch(req(rig.q_id, rig.a_id)).unwrap();

            assert_eq!(
                (
                    outcome,
                    collect_event(&mut sub, "action.done").await.is_some()
                ),
                (MembershipOutcome::Applied, true)
            );
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn concurrency_flip_keeps_pause() {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();
            rig.sched
                .set_mode(rig.q_id, QueueMode::PAUSED)
                .await
                .unwrap();

            rig.sched.reconfigure(blocking_q(rig.q_id)).await.unwrap();
            rig.sched.dispatch(req(rig.q_id, rig.a_id)).unwrap();

            let skipped = collect_event(&mut sub, "action.skipped").await.unwrap();
            assert_eq!(skipped.payload["reason"].as_str(), Some("queue_paused"));
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn unknown_queue_returns_not_found() {
            let (_dp, sched) = empty_sched().await;

            let outcome = sched
                .reconfigure(nonblocking(QueueId::new()))
                .await
                .unwrap();

            assert_eq!(outcome, MembershipOutcome::NotFound);
            sched.shutdown();
        }
    }

    mod clear {
        use super::*;

        struct ClearedRun {
            seen: Vec<Event>,
            in_flight: ActionId,
            discarded: [ActionId; 2],
        }

        async fn clear_behind_running_task() -> ClearedRun {
            let q_id = QueueId::new();
            let (a, b, c, d) = (
                ActionId::new(),
                ActionId::new(),
                ActionId::new(),
                ActionId::new(),
            );
            let (_dp, bus, sched, held) =
                serial_queue_with_held(&[(a, true), (b, false), (c, false), (d, false)], q_id)
                    .await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, a)).unwrap();
            assert!(await_action_start(&mut sub, a).await);
            sched.dispatch(req(q_id, b)).unwrap();
            sched.dispatch(req(q_id, c)).unwrap();

            sched.clear(q_id, ClearMode::KeepCurrent).await.unwrap();
            sched.dispatch(req(q_id, d)).unwrap();
            held.release_one();

            let seen = events_until_done(&mut sub, d).await.unwrap();
            sched.shutdown();
            ClearedRun {
                seen,
                in_flight: a,
                discarded: [b, c],
            }
        }

        #[tokio::test]
        async fn discards_pending_work() {
            let run = clear_behind_running_task().await;

            assert!(
                run.discarded
                    .iter()
                    .all(|id| !has(&run.seen, "action.start", *id))
            );
        }

        #[tokio::test]
        async fn keep_current_lets_in_flight_run_finish() {
            let run = clear_behind_running_task().await;

            assert!(has(&run.seen, "action.done", run.in_flight));
        }

        #[tokio::test]
        async fn cancel_current_aborts_in_flight_run() {
            let q_id = QueueId::new();
            let (a, d) = (ActionId::new(), ActionId::new());
            let (_dp, bus, sched, mut held) =
                serial_queue_with_held(&[(a, true), (d, false)], q_id).await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, a)).unwrap();
            assert!(await_action_start(&mut sub, a).await);

            sched.clear(q_id, ClearMode::CancelCurrent).await.unwrap();

            assert!(held.saw_cancelled_run().await);
            sched.shutdown();
        }

        #[tokio::test]
        async fn queue_keeps_running_work_dispatched_after_cancel_current() {
            let q_id = QueueId::new();
            let (a, d) = (ActionId::new(), ActionId::new());
            let (_dp, bus, sched, _held) =
                serial_queue_with_held(&[(a, true), (d, false)], q_id).await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, a)).unwrap();
            assert!(await_action_start(&mut sub, a).await);

            sched.clear(q_id, ClearMode::CancelCurrent).await.unwrap();
            sched.dispatch(req(q_id, d)).unwrap();

            assert!(events_until_done(&mut sub, d).await.is_some());
            sched.shutdown();
        }

        #[tokio::test]
        async fn keeps_queue_mode() {
            let rig = log_rig(nonblocking).await;
            rig.sched
                .set_mode(rig.q_id, QueueMode::PAUSED)
                .await
                .unwrap();

            rig.sched
                .clear(rig.q_id, ClearMode::KeepCurrent)
                .await
                .unwrap();

            let states = rig.sched.queue_states().await.unwrap();
            assert_eq!(
                states.get(&rig.q_id).map(|s| s.mode),
                Some(QueueMode::PAUSED)
            );
            rig.sched.shutdown();
        }

        #[tokio::test]
        async fn unknown_queue_fails_with_queue_not_found() {
            let (_dp, sched) = empty_sched().await;

            let err = sched
                .clear(QueueId::new(), ClearMode::KeepCurrent)
                .await
                .unwrap_err();

            assert!(matches!(err, EngineError::QueueNotFound(_)));
            sched.shutdown();
        }

        #[tokio::test]
        async fn publishes_queue_cleared_naming_queue() {
            let rig = log_rig(nonblocking).await;
            let mut sub = rig.bus.subscribe();

            rig.sched
                .clear(rig.q_id, ClearMode::KeepCurrent)
                .await
                .unwrap();

            assert!(await_queue_event(&mut sub, "queue.cleared", rig.q_id).await);
            rig.sched.shutdown();
        }
    }

    mod holding {
        use super::*;

        #[tokio::test]
        async fn lets_running_task_finish_but_withholds_next_one() {
            let q_id = QueueId::new();
            let (a, b) = (ActionId::new(), ActionId::new());
            let (_dp, bus, sched, held) =
                serial_queue_with_held(&[(a, true), (b, false)], q_id).await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, a)).unwrap();
            assert!(await_action_start(&mut sub, a).await);
            sched.dispatch(req(q_id, b)).unwrap();

            sched.set_mode(q_id, QueueMode::HOLDING).await.unwrap();
            held.release_one();

            let mut seen = events_until_done(&mut sub, a).await.unwrap();
            let settled = settles_at(&sched, q_id, depth(1, 0, 0)).await;
            seen.extend(buffered(&mut sub));
            assert_eq!(
                (settled, has(&seen, "action.start", b)),
                (Some(depth(1, 0, 0)), false)
            );
            sched.shutdown();
        }

        async fn three_held_dispatches() -> (
            Sandboxed<Arc<dyn DataProvider>>,
            Arc<EventBus>,
            QueueSchedulerHandle,
            QueueId,
            [ActionId; 3],
            EventSubscription,
        ) {
            let q_id = QueueId::new();
            let ids = [ActionId::new(), ActionId::new(), ActionId::new()];
            let (dp, bus, sched, _held) =
                serial_queue_with_held(&[(ids[0], false), (ids[1], false), (ids[2], false)], q_id)
                    .await;
            let sub = bus.subscribe();
            sched.set_mode(q_id, QueueMode::HOLDING).await.unwrap();
            for id in ids {
                sched.dispatch(req(q_id, id)).unwrap();
            }
            (dp, bus, sched, q_id, ids, sub)
        }

        #[tokio::test]
        async fn buffers_dispatches_without_starting_them() {
            let (_dp, _bus, sched, q_id, _ids, mut sub) = three_held_dispatches().await;

            let settled = settles_at(&sched, q_id, depth(3, 0, 0)).await;

            assert_eq!(
                (settled, ids_of(&buffered(&mut sub), "action.start")),
                (Some(depth(3, 0, 0)), Vec::<String>::new())
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn resume_runs_held_tasks_in_enqueue_order() {
            let (_dp, _bus, sched, q_id, ids, mut sub) = three_held_dispatches().await;
            settles_at(&sched, q_id, depth(3, 0, 0)).await;

            sched.set_mode(q_id, QueueMode::RUNNING).await.unwrap();

            let after_resume = events_until_done(&mut sub, ids[2])
                .await
                .unwrap_or_default();
            assert_eq!(
                ids_of(&after_resume, "action.start"),
                ids.map(|id| id.to_string()).to_vec()
            );
            sched.shutdown();
        }
    }

    mod draining {
        use super::*;

        async fn drain_with_buffered_and_late_work() -> (Option<Vec<Event>>, ActionId) {
            let q_id = QueueId::new();
            let (a, b, c) = (ActionId::new(), ActionId::new(), ActionId::new());
            let (_dp, bus, sched, held) =
                serial_queue_with_held(&[(a, true), (b, false), (c, false)], q_id).await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, a)).unwrap();
            assert!(await_action_start(&mut sub, a).await);
            sched.dispatch(req(q_id, b)).unwrap();

            sched.set_mode(q_id, QueueMode::DRAINING).await.unwrap();
            sched.dispatch(req(q_id, c)).unwrap();
            held.release_one();

            let seen = events_until(&mut sub, |seen| {
                has(seen, "action.done", b) && !skip_reasons(seen).is_empty()
            })
            .await;
            sched.shutdown();
            (seen, c)
        }

        #[tokio::test]
        async fn keeps_running_work_buffered_before_switch() {
            let (seen, _) = drain_with_buffered_and_late_work().await;

            assert!(seen.is_some());
        }

        #[tokio::test]
        async fn never_starts_work_dispatched_after_switch() {
            let (seen, late) = drain_with_buffered_and_late_work().await;

            assert!(!has(&seen.unwrap(), "action.start", late));
        }

        #[tokio::test]
        async fn refuses_late_work_with_draining_reason() {
            let (seen, _) = drain_with_buffered_and_late_work().await;

            assert_eq!(skip_reasons(&seen.unwrap()), vec!["queue_draining"]);
        }
    }

    mod queue_states {
        use super::*;

        #[tokio::test]
        async fn counts_running_task_in_flight_with_waiting_ones_pending() {
            let q_id = QueueId::new();
            let (a, b, c) = (ActionId::new(), ActionId::new(), ActionId::new());
            let (_dp, bus, sched, _held) =
                serial_queue_with_held(&[(a, true), (b, false), (c, false)], q_id).await;
            let mut sub = bus.subscribe();
            sched.dispatch(req(q_id, a)).unwrap();
            assert!(await_action_start(&mut sub, a).await);

            sched.dispatch(req(q_id, b)).unwrap();
            sched.dispatch(req(q_id, c)).unwrap();

            let state = sched.queue_states().await.unwrap().remove(&q_id).unwrap();
            assert_eq!((state.in_flight, state.pending), (1, 2));
            sched.shutdown();
        }
    }

    mod overflow {
        use super::*;

        #[tokio::test]
        async fn buffers_exactly_cap() {
            let (q_id, _bus, sched) = frozen_queue_filled_to_cap().await;

            sched.dispatch(req(q_id, ActionId::new())).unwrap();

            let state = sched.queue_states().await.unwrap().remove(&q_id).unwrap();
            assert_eq!(state.pending, MAX_PENDING_PER_QUEUE);
            sched.shutdown();
        }

        #[tokio::test]
        async fn counts_dispatch_past_cap() {
            let (q_id, _bus, sched) = frozen_queue_filled_to_cap().await;

            sched.dispatch(req(q_id, ActionId::new())).unwrap();

            let state = sched.queue_states().await.unwrap().remove(&q_id).unwrap();
            assert_eq!(state.overflowed, 1);
            sched.shutdown();
        }

        #[tokio::test]
        async fn skips_dispatch_past_cap_with_overflow_reason() {
            let (q_id, bus, sched) = frozen_queue_filled_to_cap().await;
            let mut sub = bus.subscribe();

            sched.dispatch(req(q_id, ActionId::new())).unwrap();

            let skipped = collect_event(&mut sub, "action.skipped").await.unwrap();
            assert_eq!(
                skipped.payload["reason"].as_str(),
                Some("queue_pending_overflow")
            );
            sched.shutdown();
        }

        #[rstest]
        #[case::no_op_mode_set(QueueMode::HOLDING, 1)]
        #[case::real_mode_change(QueueMode::PAUSED, 0)]
        #[tokio::test]
        async fn count_resets_only_on_real_mode_change(
            #[case] mode: QueueMode,
            #[case] expected: u64,
        ) {
            let (q_id, _bus, sched) = frozen_queue_filled_to_cap().await;
            sched.dispatch(req(q_id, ActionId::new())).unwrap();

            sched.set_mode(q_id, mode).await.unwrap();

            let state = sched.queue_states().await.unwrap().remove(&q_id).unwrap();
            assert_eq!(state.overflowed, expected);
            sched.shutdown();
        }
    }

    mod gate {
        use super::*;

        #[test]
        fn take_admits_up_to_limit() {
            let gate = ConcurrencyGate::new(2);

            assert_eq!([gate.take(), gate.take()], [true, true]);
        }

        #[test]
        fn take_at_limit_refuses_without_counting() {
            let gate = ConcurrencyGate::new(2);
            gate.take();
            gate.take();

            assert_eq!((gate.take(), outstanding(&gate)), (false, 2));
        }

        #[tokio::test]
        async fn dropping_permit_frees_exactly_one_slot() {
            let gate = ConcurrencyGate::new(2);
            let first = gate.acquire().await;
            let _second = gate.acquire().await;

            drop(first);

            assert_eq!([gate.take(), gate.take()], [true, false]);
        }

        #[tokio::test]
        async fn lowered_limit_keeps_held_permits() {
            let gate = ConcurrencyGate::new(3);
            let _held = [
                gate.acquire().await,
                gate.acquire().await,
                gate.acquire().await,
            ];

            let previous = gate.replace_limit(1);

            assert_eq!((previous, outstanding(&gate)), (3, 3));
        }

        #[rstest]
        #[case::two_held(2, false)]
        #[case::one_held(1, false)]
        #[case::none_held(0, true)]
        #[tokio::test]
        async fn lowered_limit_admits_only_once_old_permits_drop_below_it(
            #[case] still_held: usize,
            #[case] admits: bool,
        ) {
            let gate = ConcurrencyGate::new(3);
            let mut held = vec![
                gate.acquire().await,
                gate.acquire().await,
                gate.acquire().await,
            ];
            gate.replace_limit(1);

            held.truncate(still_held);

            assert_eq!(gate.take(), admits);
        }

        #[tokio::test(start_paused = true)]
        async fn widened_limit_wakes_blocked_acquire() {
            let gate = ConcurrencyGate::new(1);
            let _held = gate.acquire().await;
            let waiter = tokio::spawn({
                let gate = gate.clone();
                async move { gate.acquire().await }
            });
            tokio::task::yield_now().await;
            assert!(!waiter.is_finished());

            gate.replace_limit(2);

            assert!(tokio::time::timeout(HANG_GUARD, waiter).await.is_ok());
        }
    }

    mod depth_watch {
        use super::*;

        #[tokio::test]
        async fn counts_work_held_by_frozen_queue() {
            let q_id = QueueId::new();
            let a_id = ActionId::new();
            let (_dp, sched) = held_log_queues(&[q_id], a_id).await;
            let mut watch = sched.watch_depths();

            for _ in 0..3 {
                sched.dispatch(req(q_id, a_id)).unwrap();
            }

            assert_eq!(
                settled_depth(&mut watch, q_id, depth(3, 0, 0)).await,
                Some(depth(3, 0, 0))
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn empties_once_frozen_queue_runs() {
            let q_id = QueueId::new();
            let a_id = ActionId::new();
            let (_dp, sched) = held_log_queues(&[q_id], a_id).await;
            let mut watch = sched.watch_depths();
            for _ in 0..3 {
                sched.dispatch(req(q_id, a_id)).unwrap();
            }
            settled_depth(&mut watch, q_id, depth(3, 0, 0)).await;

            sched.set_mode(q_id, QueueMode::RUNNING).await.unwrap();

            assert_eq!(
                settled_depth(&mut watch, q_id, depth(0, 0, 0)).await,
                Some(depth(0, 0, 0))
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn shows_running_task_in_flight() {
            let q_id = QueueId::new();
            let (a, b) = (ActionId::new(), ActionId::new());
            let (_dp, _bus, sched, _held) =
                serial_queue_with_held(&[(a, true), (b, false)], q_id).await;
            let mut watch = sched.watch_depths();

            sched.dispatch(req(q_id, a)).unwrap();
            sched.dispatch(req(q_id, b)).unwrap();

            assert_eq!(
                settled_depth(&mut watch, q_id, depth(1, 1, 0)).await,
                Some(depth(1, 1, 0))
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn clears_once_every_task_finishes() {
            let q_id = QueueId::new();
            let (a, b) = (ActionId::new(), ActionId::new());
            let (_dp, _bus, sched, held) =
                serial_queue_with_held(&[(a, true), (b, false)], q_id).await;
            let mut watch = sched.watch_depths();
            sched.dispatch(req(q_id, a)).unwrap();
            sched.dispatch(req(q_id, b)).unwrap();
            settled_depth(&mut watch, q_id, depth(1, 1, 0)).await;

            held.release_one();

            assert_eq!(
                settled_depth(&mut watch, q_id, depth(0, 0, 0)).await,
                Some(depth(0, 0, 0))
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn carries_overflow_count() {
            let (q_id, _bus, sched) = frozen_queue_filled_to_cap().await;
            let mut watch = sched.watch_depths();

            sched.dispatch(req(q_id, ActionId::new())).unwrap();

            assert_eq!(
                settled_depth(&mut watch, q_id, depth(MAX_PENDING_PER_QUEUE, 0, 1)).await,
                Some(depth(MAX_PENDING_PER_QUEUE, 0, 1))
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn clearing_held_queue_publishes_empty_pending_depth() {
            let q_id = QueueId::new();
            let a_id = ActionId::new();
            let (_dp, sched) = held_log_queues(&[q_id], a_id).await;
            let mut watch = sched.watch_depths();
            for _ in 0..2 {
                sched.dispatch(req(q_id, a_id)).unwrap();
            }
            settled_depth(&mut watch, q_id, depth(2, 0, 0)).await;

            sched.clear(q_id, ClearMode::KeepCurrent).await.unwrap();

            assert_eq!(watch.current().get(&q_id), Some(&depth(0, 0, 0)));
            sched.shutdown();
        }

        #[tokio::test]
        async fn keeps_each_queue_on_its_own_counts() {
            let (first, second) = (QueueId::new(), QueueId::new());
            let a_id = ActionId::new();
            let (_dp, sched) = held_log_queues(&[first, second], a_id).await;
            let mut watch = sched.watch_depths();

            for _ in 0..2 {
                sched.dispatch(req(first, a_id)).unwrap();
            }
            sched.dispatch(req(second, a_id)).unwrap();

            let depths = await_depths(&mut watch, |depths| {
                depths.values().map(|depth| depth.pending).sum::<usize>() == 3
            })
            .await;
            assert_eq!(
                (
                    depths.get(&first).map(|d| d.pending),
                    depths.get(&second).map(|d| d.pending)
                ),
                (Some(2), Some(1))
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn registered_queue_joins_at_zero_depth() {
            let (_dp, sched) = empty_sched().await;
            let q_id = QueueId::new();
            let watch = sched.watch_depths();

            sched.register(nonblocking(q_id)).await.unwrap();

            assert_eq!(watch.current().get(&q_id).copied(), Some(depth(0, 0, 0)));
            sched.shutdown();
        }
    }

    mod pending_buffer {
        use super::*;

        #[test]
        fn each_lane_takes_its_own_tasks_in_arrival_order_past_other_lane() {
            let gated = QueueAdmission::default();
            let (buffer, ids) = buffer_of(&[ALONGSIDE, gated, ALONGSIDE, gated]);

            let taken = (
                drain_lane(&buffer, Lane::Gated, false),
                drain_lane(&buffer, Lane::Alongside, false),
            );

            assert_eq!(taken, (vec![ids[1], ids[3]], vec![ids[0], ids[2]]));
        }

        #[test]
        fn frozen_lane_takes_only_its_bypass_pause_tasks() {
            let (buffer, ids) = buffer_of(&[ALONGSIDE, BYPASS_PAUSE, BYPASS_ALONGSIDE]);

            let taken = drain_lane(&buffer, Lane::Alongside, true);

            assert_eq!((taken, buffer.len()), (vec![ids[2]], 2));
        }
    }

    mod mode_event {
        use super::*;

        fn changed(mode: QueueMode) -> QueueModeChanged {
            QueueModeChanged {
                queue_id: QueueId::new(),
                queue_name: "serial".to_owned(),
                mode,
            }
        }

        #[rstest]
        #[case::running(QueueMode::RUNNING, "queue.resumed", "running", "accept")]
        #[case::draining(QueueMode::DRAINING, "queue.draining", "running", "skip")]
        #[case::holding(QueueMode::HOLDING, "queue.held", "frozen", "accept")]
        #[case::paused(QueueMode::PAUSED, "queue.paused", "frozen", "skip")]
        fn keeps_wire_shape(
            #[case] mode: QueueMode,
            #[case] kind: &str,
            #[case] processing: &str,
            #[case] intake: &str,
        ) {
            let changed = changed(mode);

            let event = changed.clone().into_event();

            assert_eq!(
                (event.source, event.kind.as_str(), &event.payload),
                (
                    EventSource::Core,
                    kind,
                    &json!({
                        "queue_id": changed.queue_id.to_string(),
                        "queue_name": "serial",
                        "processing": processing,
                        "intake": intake,
                    })
                )
            );
        }

        #[rstest]
        #[case::running(QueueMode::RUNNING)]
        #[case::draining(QueueMode::DRAINING)]
        #[case::holding(QueueMode::HOLDING)]
        #[case::paused(QueueMode::PAUSED)]
        fn decodes_back_from_own_event(#[case] mode: QueueMode) {
            let changed = changed(mode);

            let event = changed.clone().into_event();

            assert_eq!(QueueModeChanged::from_event(&event), Some(changed));
        }

        #[test]
        fn payload_under_non_mode_kind_does_not_decode() {
            let event = changed(QueueMode::PAUSED).into_event();
            let cleared = Event::new(EventSource::Core, "queue.cleared", event.payload);

            assert_eq!(QueueModeChanged::from_event(&cleared), None);
        }

        fn valid_queue_id() -> String {
            QueueId::new().to_string()
        }

        #[rstest]
        #[case::missing_queue_id(json!({ "processing": "frozen", "intake": "skip" }))]
        #[case::malformed_queue_id(
            json!({ "queue_id": "not-a-queue-id", "processing": "frozen", "intake": "skip" })
        )]
        #[case::capitalized_processing(
            json!({ "queue_id": valid_queue_id(), "processing": "Frozen", "intake": "skip" })
        )]
        #[case::unknown_intake(
            json!({ "queue_id": valid_queue_id(), "processing": "frozen", "intake": "hoard" })
        )]
        #[case::missing_processing(json!({ "queue_id": valid_queue_id(), "intake": "skip" }))]
        #[case::null_payload(serde_json::Value::Null)]
        fn mode_kind_with_unreadable_payload_does_not_decode(#[case] payload: serde_json::Value) {
            let event = Event::new(EventSource::Core, "queue.paused", payload);

            assert_eq!(QueueModeChanged::from_event(&event), None);
        }

        #[test]
        fn payload_without_queue_name_decodes_with_empty_name() {
            let queue_id = QueueId::new();
            let event = Event::new(
                EventSource::Core,
                "queue.held",
                json!({ "queue_id": queue_id.to_string(), "processing": "frozen", "intake": "accept" }),
            );

            assert_eq!(
                QueueModeChanged::from_event(&event),
                Some(QueueModeChanged {
                    queue_id,
                    queue_name: String::new(),
                    mode: QueueMode::HOLDING,
                })
            );
        }
    }

    mod mode_axes {
        use super::*;

        fn running_wire() -> serde_json::Value {
            json!({ "processing": "running", "intake": "accept" })
        }

        fn paused_wire() -> serde_json::Value {
            json!({ "processing": "frozen", "intake": "skip" })
        }

        #[rstest]
        #[case::running(QueueMode::RUNNING, running_wire())]
        #[case::paused(QueueMode::PAUSED, paused_wire())]
        fn serialize_lowercase(#[case] mode: QueueMode, #[case] wire: serde_json::Value) {
            assert_eq!(serde_json::to_value(mode).ok(), Some(wire));
        }

        #[rstest]
        #[case::running(QueueMode::RUNNING, running_wire())]
        #[case::paused(QueueMode::PAUSED, paused_wire())]
        fn read_lowercase(#[case] mode: QueueMode, #[case] wire: serde_json::Value) {
            assert_eq!(serde_json::from_value::<QueueMode>(wire).ok(), Some(mode));
        }

        #[rstest]
        #[case::title_case("Running")]
        #[case::upper_case("FROZEN")]
        fn processing_rejects_other_casing(#[case] wire: &str) {
            assert!(serde_json::from_value::<QueueProcessing>(json!(wire)).is_err());
        }

        #[rstest]
        #[case::title_case("Accept")]
        #[case::upper_case("SKIP")]
        fn intake_rejects_other_casing(#[case] wire: &str) {
            assert!(serde_json::from_value::<QueueIntake>(json!(wire)).is_err());
        }
    }

    mod offer {
        use super::*;

        #[rstest]
        #[case::paused(QueueMode::PAUSED, RunRefusal::QueuePaused)]
        #[case::holding_at_cap(QueueMode::HOLDING, RunRefusal::QueueOverflow)]
        #[tokio::test]
        async fn reports_reason_queue_refuses_run(
            #[case] mode: QueueMode,
            #[case] expected: RunRefusal,
        ) {
            let (q_id, _bus, sched) = frozen_queue_filled_to_cap().await;
            sched.set_mode(q_id, mode).await.unwrap();

            let offered = sched.offer(req(q_id, ActionId::new())).await;

            assert!(
                matches!(offered, Err(EngineError::QueueRefused(reason)) if reason == expected),
                "{offered:?}"
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn unknown_queue_is_refused_as_not_found() {
            let (_dp, sched) = empty_sched().await;

            let offered = sched.offer(req(QueueId::new(), ActionId::new())).await;

            assert!(
                matches!(
                    offered,
                    Err(EngineError::QueueRefused(RunRefusal::QueueNotFound))
                ),
                "{offered:?}"
            );
            sched.shutdown();
        }

        #[tokio::test]
        async fn holding_queue_accepts_run_below_cap() {
            let rig = log_rig(nonblocking).await;
            rig.sched
                .set_mode(rig.q_id, QueueMode::HOLDING)
                .await
                .unwrap();

            let offered = rig.sched.offer(req(rig.q_id, ActionId::new())).await;

            let state = rig
                .sched
                .queue_states()
                .await
                .unwrap()
                .remove(&rig.q_id)
                .unwrap();
            assert_eq!((offered.is_ok(), state.pending), (true, 1));
            rig.sched.shutdown();
        }
    }

    mod running_list {
        use super::*;

        #[test]
        fn follows_launch_order() {
            let id = QueueId::new();
            let (board, tracker) = tracked(id);
            let runs = [ActionId::new(), ActionId::new(), ActionId::new()];

            for run in runs {
                tracker.register(CancelSignal::new(), run);
            }

            assert_eq!(running_ids(&board, id), runs);
        }

        #[test]
        fn drops_finished_run() {
            let id = QueueId::new();
            let (board, tracker) = tracked(id);
            let (first, second, third) = (ActionId::new(), ActionId::new(), ActionId::new());
            tracker.register(CancelSignal::new(), first);
            let middle = tracker.register(CancelSignal::new(), second);
            tracker.register(CancelSignal::new(), third);

            tracker.complete(middle);

            assert_eq!(running_ids(&board, id), vec![first, third]);
        }

        #[test]
        fn cancel_all_signals_every_run() {
            let (_board, tracker) = tracked(QueueId::new());
            let signals = [CancelSignal::new(), CancelSignal::new()];
            for signal in &signals {
                tracker.register(signal.clone(), ActionId::new());
            }

            tracker.cancel_all();

            assert!(signals.iter().all(CancelSignal::is_cancelled));
        }

        #[test]
        fn last_completion_after_cancel_all_clears_list() {
            let id = QueueId::new();
            let (board, tracker) = tracked(id);
            let run = tracker.register(CancelSignal::new(), ActionId::new());
            tracker.register(CancelSignal::new(), ActionId::new());

            tracker.cancel_all();
            tracker.complete(run);

            assert_eq!(running_ids(&board, id), Vec::new());
        }
    }
}
