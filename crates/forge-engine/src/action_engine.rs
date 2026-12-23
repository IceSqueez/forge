use crate::chain::skipped_telemetry;
use crate::error::EngineError;
use std::sync::Arc;
use std::time::Duration;

use forge_events::{
    ActionDone, ActionSkipped, ActionStarted, EventPublisher, EventSource, QuickActionDone,
    RunOutcome, SubActionRun, TypedEvent,
};
use forge_net::{TaskOwner, TaskShutdown};
use forge_registry::{
    CancelSignal, ChainSignal, ControlCell, RunContext, RunningAction, StopMark, SubActionRegistry,
    TelemetrySink,
};
use forge_storage::{ActionExecution, ActionRepo, ExecutionStatus, HistoryRepo, RunRefusal};
use forge_types::{
    Action, ActionId, ArgStack, DEFAULT_QUEUE_ID, DataOrigin, EventId, ExecutionContext,
    ExecutionMetadata, ExecutionOutcome, MessageRef, NamesLanguage, QueueId, RehearsalKind,
    SubActionOutcome, SubActionStep, UserText, VerbatimText,
};
use time::OffsetDateTime;
use tokio::sync::{mpsc, oneshot};
use tracing::{info, warn};

use crate::EngineTunables;
use crate::action_cancel::ActionCancelRegistry;
use crate::catalog::Catalog;
use crate::chain::{ChainEngine, pick_steps};
use crate::engine_messages;
use crate::quick_action_executor::GatedLeafExecutor;
use crate::run_history::RunHistoryWriter;
use crate::run_watch::RunEnd;
use crate::scheduled_runs::ScheduledOrigin;
use forge_bus::DateNamesHandle;
use forge_bus::EventBus;
use forge_bus::LineageHold;
use forge_integration_lifecycle::IntegrationGate;

const EXECUTION_INTAKE_CAPACITY: usize = 256;
const CAUSATION_DEPTH_SKIP_REASON: &str = "causation_depth_exceeded";
const QUICK_ACTION_INTAKE_CAPACITY: usize = 64;
const MAX_CAUSATION_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickActionOrigin {
    pub builtin_id: String,
    pub label: String,
}

struct QuickActionRequest {
    step: SubActionStep,
    builtin_id: String,
    label: String,
    caused_by: Option<EventId>,
    outcome: oneshot::Sender<SubActionOutcome>,
}

pub struct PendingQuickAction(oneshot::Receiver<SubActionOutcome>);

impl PendingQuickAction {
    pub async fn outcome(self) -> Result<SubActionOutcome, EngineError> {
        self.0.await.map_err(|_| EngineError::EngineNoOutcome)
    }
}

#[derive(Clone)]
pub struct ActionEngineHandle {
    sender: mpsc::Sender<EngineJob>,
    quick_sender: mpsc::Sender<QuickActionRequest>,
    tasks: TaskOwner,
    integrations: IntegrationGate,
}

pub struct ExecutionRequest {
    pub action_id: ActionId,
    pub trigger_event_id: EventId,
    pub trigger_kind: Option<String>,
    pub manual_test: bool,
    pub initial_args: forge_types::ArgStack,
}

struct EngineJob {
    request: ExecutionRequest,
    origin: Option<ScheduledOrigin>,
    cancel: CancelSignal,
    on_complete: Option<oneshot::Sender<RunEnd>>,
}

impl ActionEngineHandle {
    pub async fn dispatch(&self, req: ExecutionRequest) -> Result<(), EngineError> {
        self.sender
            .send(EngineJob {
                request: req,
                origin: None,
                cancel: CancelSignal::new(),
                on_complete: None,
            })
            .await
            .map_err(|_| EngineError::EngineChannelClosed)
    }

    pub(crate) async fn dispatch_tracked(
        &self,
        req: ExecutionRequest,
        cancel: CancelSignal,
        on_complete: oneshot::Sender<RunEnd>,
    ) -> Result<(), EngineError> {
        self.send_tracked(req, None, cancel, on_complete).await
    }

    pub(crate) async fn dispatch_scheduled_tracked(
        &self,
        req: ExecutionRequest,
        origin: ScheduledOrigin,
        cancel: CancelSignal,
        on_complete: oneshot::Sender<RunEnd>,
    ) -> Result<(), EngineError> {
        self.send_tracked(req, Some(origin), cancel, on_complete)
            .await
    }

    async fn send_tracked(
        &self,
        req: ExecutionRequest,
        origin: Option<ScheduledOrigin>,
        cancel: CancelSignal,
        on_complete: oneshot::Sender<RunEnd>,
    ) -> Result<(), EngineError> {
        self.sender
            .send(EngineJob {
                request: req,
                origin,
                cancel,
                on_complete: Some(on_complete),
            })
            .await
            .map_err(|_| EngineError::EngineChannelClosed)
    }

    pub async fn execute_quick_action(
        &self,
        step: SubActionStep,
        origin: QuickActionOrigin,
        caused_by: Option<EventId>,
    ) -> Result<PendingQuickAction, EngineError> {
        let QuickActionOrigin { builtin_id, label } = origin;
        let (outcome, pending) = oneshot::channel();
        self.quick_sender
            .send(QuickActionRequest {
                step,
                builtin_id,
                label,
                caused_by,
                outcome,
            })
            .await
            .map_err(|_| EngineError::EngineChannelClosed)?;
        Ok(PendingQuickAction(pending))
    }

    pub fn integration_gate(&self) -> &IntegrationGate {
        &self.integrations
    }

    pub fn shutdown(&self) {
        self.tasks.request_stop();
    }

    pub async fn stopped(&self, grace: Duration) -> TaskShutdown {
        self.tasks.shutdown(grace).await
    }
}

struct ActionEngine {
    bus: Arc<EventBus>,
    catalog: Arc<Catalog>,
    actions: Arc<dyn ActionRepo>,
    history: RunHistoryWriter,
    chain_engine: Arc<ChainEngine>,
    cancel_registry: Arc<ActionCancelRegistry>,
    tasks: TaskOwner,
}

impl ActionEngine {
    fn spawn(parts: ActionEngineParts) -> ActionEngineHandle {
        let ActionEngineParts {
            bus,
            catalog,
            actions,
            history,
            sub_action_registry,
            cancel_registry,
            date_names,
            config,
        } = parts;
        let (tx, rx) = mpsc::channel(EXECUTION_INTAKE_CAPACITY);
        let (quick_tx, quick_rx) = mpsc::channel(QUICK_ACTION_INTAKE_CAPACITY);
        let tasks = TaskOwner::new();
        let gate = Arc::new(crate::condition::ConditionGate::new(&config));
        let chain_engine = Arc::new(ChainEngine::new(
            Arc::clone(&sub_action_registry),
            Arc::clone(&bus),
            gate,
            date_names.clone(),
            config,
        ));
        let integrations = chain_engine.integration_gate().clone();
        let history = RunHistoryWriter::spawn(&bus, history, Arc::clone(&actions));
        let engine = Arc::new(Self {
            bus: Arc::clone(&bus),
            catalog,
            actions,
            history: history.clone(),
            chain_engine,
            cancel_registry,
            tasks: tasks.clone(),
        });
        tasks.spawn(Self::run(engine, rx));
        tasks.spawn(run_quick_action_loop(
            quick_rx,
            tasks.clone(),
            bus,
            history,
            sub_action_registry,
            integrations.clone(),
            date_names,
        ));
        ActionEngineHandle {
            sender: tx,
            quick_sender: quick_tx,
            tasks,
            integrations,
        }
    }

    async fn run(engine: Arc<Self>, mut input: mpsc::Receiver<EngineJob>) {
        loop {
            tokio::select! {
                biased;
                () = engine.tasks.stopped() => {
                    let cancelled = engine.cancel_registry.cancel_all();
                    info!(cancelled, "action engine stopped");
                    return;
                }
                job = input.recv() => match job {
                    Some(job) => engine.start(job),
                    None => return,
                },
            }
        }
    }

    fn start(self: &Arc<Self>, job: EngineJob) {
        let EngineJob {
            request,
            origin,
            cancel,
            on_complete,
        } = job;
        let cancel_guard = CancelGuard {
            exec_id: self
                .cancel_registry
                .register(request.action_id, cancel.clone()),
            registry: Arc::clone(&self.cancel_registry),
            action_id: request.action_id,
        };
        let engine = Arc::clone(self);
        self.tasks.spawn(async move {
            let end = engine.run_execution(request, origin, &cancel).await;
            drop(cancel_guard);
            if let Some(done) = on_complete {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the caller may stop waiting for completion"
                )]
                let _ = done.send(end);
            }
        });
    }

    async fn refuse_unrunnable(&self, req: ExecutionRequest, origin: Option<ScheduledOrigin>) {
        let (reason, queue_id, failure) = match self.actions.get(req.action_id).await {
            Ok(Some(action)) => (
                RunRefusal::ActionDisabled,
                action.queue_id,
                engine_messages::action_disabled(),
            ),
            Ok(None) => (
                RunRefusal::ActionNotFound,
                DEFAULT_QUEUE_ID,
                engine_messages::unknown_action(req.action_id),
            ),
            Err(e) => (
                RunRefusal::ActionsUnavailable,
                DEFAULT_QUEUE_ID,
                engine_messages::storage_failed(e),
            ),
        };
        self.refuse(req, origin, reason, queue_id, failure);
    }

    fn refuse(
        &self,
        req: ExecutionRequest,
        origin: Option<ScheduledOrigin>,
        reason: RunRefusal,
        queue_id: QueueId,
        failure: MessageRef,
    ) {
        warn!(action = %req.action_id, %reason, "action run refused");
        self.bus.publish(
            ActionSkipped {
                action_id: req.action_id,
                reason: reason.code().to_owned(),
                queue_id,
            }
            .into_event(EventSource::Core, Some(req.trigger_event_id)),
        );
        let started_at = OffsetDateTime::now_utc();
        let data_origin = self.run_data_origin(&req, origin.as_ref());
        let ctx = ExecutionContext {
            action_id: req.action_id,
            metadata: run_metadata(origin, &req, self.rehearsal_of(&req)),
            arg_stack_snapshot: req.initial_args.snapshot(),
            started_at,
            completed_at: Some(started_at),
            telemetry: Vec::new(),
            outcome: ExecutionOutcome::Failed(failure.into()),
            data_origin,
        };
        self.history.record(ctx, None);
    }

    fn refuse_too_deep(
        &self,
        action: &Action,
        trigger_event_id: EventId,
        metadata: ExecutionMetadata,
        data_origin: DataOrigin,
        arg_stack: ArgStack,
        started_at: OffsetDateTime,
    ) {
        warn!(
            action = %action.id,
            action_name = %action.name,
            event = %trigger_event_id,
            max_depth = MAX_CAUSATION_DEPTH,
            "action not started: its triggering event descends from too many action runs, likely an event loop between actions"
        );
        self.bus.publish(
            ActionSkipped {
                action_id: action.id,
                reason: CAUSATION_DEPTH_SKIP_REASON.to_owned(),
                queue_id: action.queue_id,
            }
            .into_event(EventSource::Core, Some(trigger_event_id)),
        );
        let ctx = ExecutionContext {
            action_id: action.id,
            metadata,
            arg_stack_snapshot: arg_stack.snapshot(),
            started_at,
            completed_at: Some(started_at),
            telemetry: Vec::new(),
            outcome: ExecutionOutcome::Failed(
                engine_messages::run_depth_exceeded(MAX_CAUSATION_DEPTH).into(),
            ),
            data_origin,
        };
        self.history.record(ctx, None);
    }

    async fn run_execution(
        &self,
        req: ExecutionRequest,
        origin: Option<ScheduledOrigin>,
        cancel: &CancelSignal,
    ) -> RunEnd {
        let action = match self.catalog.current().await {
            Ok(catalog) => match catalog.action(req.action_id) {
                Some(action) => Arc::clone(action),
                None => {
                    self.refuse_unrunnable(req, origin).await;
                    return RunEnd::NotStarted;
                }
            },
            Err(e) => {
                warn!(error = %e, "action catalog rebuild failed");
                self.refuse(
                    req,
                    origin,
                    RunRefusal::ActionsUnavailable,
                    DEFAULT_QUEUE_ID,
                    engine_messages::storage_failed(e),
                );
                return RunEnd::NotStarted;
            }
        };

        let rehearsal = self.rehearsal_of(&req);
        let data_origin = self.run_data_origin(&req, origin.as_ref());
        let metadata = run_metadata(origin, &req, rehearsal);
        let arg_stack = req.initial_args;
        let started_at = OffsetDateTime::now_utc();
        let manual_test = req.manual_test;

        let trigger_depth = self.bus.causation_depth(req.trigger_event_id);
        if usize::from(trigger_depth) >= MAX_CAUSATION_DEPTH {
            self.refuse_too_deep(
                &action,
                req.trigger_event_id,
                metadata,
                data_origin,
                arg_stack,
                started_at,
            );
            return RunEnd::NotStarted;
        }

        let mut ctx = ExecutionContext {
            action_id: req.action_id,
            metadata,
            arg_stack_snapshot: arg_stack.snapshot(),
            started_at,
            completed_at: None,
            telemetry: Vec::new(),
            outcome: ExecutionOutcome::Success,
            data_origin,
        };

        let (start_event_id, _lineage) =
            self.announce_start(&action, req.trigger_event_id, trigger_depth, rehearsal);

        let pick = pick_steps(&action);

        let running = RunningAction {
            action_id: action.id,
            start_event_id,
            trigger_event_id: req.trigger_event_id,
            rehearsal,
        };
        let run = self
            .chain_engine
            .run_action(running, &pick, &arg_stack, cancel)
            .await;

        ctx.telemetry = run.telemetry;
        ctx.outcome = if cancel.is_cancelled() {
            ExecutionOutcome::Cancelled
        } else {
            run_outcome(run.signal)
        };
        ctx.completed_at = Some(OffsetDateTime::now_utc());

        let outcome = ctx.outcome.clone();
        self.finish_run(&action, ctx, manual_test, start_event_id);
        RunEnd::Finished(outcome)
    }

    fn run_data_origin(
        &self,
        req: &ExecutionRequest,
        scheduled: Option<&ScheduledOrigin>,
    ) -> DataOrigin {
        scheduled.map_or_else(
            || self.bus.data_origin_of(req.trigger_event_id),
            ScheduledOrigin::data_origin,
        )
    }

    fn rehearsal_of(&self, req: &ExecutionRequest) -> Option<RehearsalKind> {
        self.bus
            .rehearsal_of(req.trigger_event_id)
            .or(req.manual_test.then_some(RehearsalKind::TestRun))
    }

    fn announce_start(
        &self,
        action: &Action,
        trigger_event_id: EventId,
        trigger_depth: u16,
        rehearsal: Option<RehearsalKind>,
    ) -> (EventId, LineageHold<'_>) {
        let mut start_event = ActionStarted {
            action_id: action.id,
            action_name: action.name.clone(),
            sub_action_count: action.sub_actions.len(),
        }
        .into_event(EventSource::Core, Some(trigger_event_id));
        start_event.causation_depth = trigger_depth.saturating_add(1);
        if rehearsal == Some(RehearsalKind::TestRun) {
            start_event.mark_test_in_object_payload();
        }
        let start_event_id = start_event.id;
        let lineage = self.bus.hold_lineage(&start_event);
        self.bus.publish(start_event);
        (start_event_id, lineage)
    }

    fn finish_run(
        &self,
        action: &Action,
        ctx: ExecutionContext,
        manual_test: bool,
        start_event_id: EventId,
    ) {
        let total_ms: u64 = ctx
            .telemetry
            .iter()
            .filter(|t| !t.is_nested())
            .map(|t| t.duration_ms)
            .sum();

        let execution = match &ctx.outcome {
            ExecutionOutcome::Success => Some(ExecutionStatus::Success),
            ExecutionOutcome::Failed(_) => Some(ExecutionStatus::Error),
            ExecutionOutcome::Cancelled => None,
        }
        .filter(|_| !ctx.metadata.is_rehearsal())
        .map(|status| ActionExecution {
            action_id: action.id,
            started_at: ctx.started_at,
            duration_ms: total_ms,
            status,
        });
        let done = match &ctx.outcome {
            ExecutionOutcome::Success => Some((RunOutcome::Success, None)),
            ExecutionOutcome::Failed(reason) => Some((RunOutcome::Failed, Some(reason.clone()))),
            ExecutionOutcome::Cancelled => None,
        }
        .map(|(outcome, reason)| ActionDone {
            action_id: action.id,
            action_name: action.name.clone(),
            outcome,
            total_ms,
            manual_test,
            reason: reason.as_ref().map(UserText::code_or_text),
            reason_text: reason,
        });
        self.history.record(ctx, execution);

        if let Some(done) = done {
            self.bus
                .publish(done.into_event(EventSource::Core, Some(start_event_id)));
        }
    }
}

fn run_metadata(
    origin: Option<ScheduledOrigin>,
    req: &ExecutionRequest,
    rehearsal: Option<RehearsalKind>,
) -> ExecutionMetadata {
    let event_id = req.trigger_event_id;
    match (rehearsal, origin) {
        (Some(rehearsal), _) => ExecutionMetadata::Rehearsal {
            event_id,
            trigger_kind: req.trigger_kind.clone(),
            rehearsal,
        },
        (None, Some(origin)) => origin.into_metadata(event_id),
        (None, None) => ExecutionMetadata::Trigger {
            event_id,
            trigger_kind: req.trigger_kind.clone(),
        },
    }
}

fn run_outcome(signal: ChainSignal) -> ExecutionOutcome {
    match signal {
        ChainSignal::Completed
        | ChainSignal::Break
        | ChainSignal::Continue
        | ChainSignal::Stop(StopMark::Completed) => ExecutionOutcome::Success,
        ChainSignal::Stop(StopMark::Failed { reason }) => ExecutionOutcome::Failed(match reason {
            Some(reason) => VerbatimText::new(reason).into(),
            None => engine_messages::action_stopped().into(),
        }),
        ChainSignal::Error(msg) => ExecutionOutcome::Failed(msg),
        ChainSignal::Aborted => ExecutionOutcome::Cancelled,
    }
}

struct CancelGuard {
    registry: Arc<ActionCancelRegistry>,
    action_id: ActionId,
    exec_id: u64,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        self.registry.deregister(self.action_id, self.exec_id);
    }
}

async fn run_quick_action_loop(
    mut rx: mpsc::Receiver<QuickActionRequest>,
    tasks: TaskOwner,
    bus: Arc<EventBus>,
    history: RunHistoryWriter,
    sub_action_registry: Arc<SubActionRegistry>,
    integrations: IntegrationGate,
    date_names: DateNamesHandle,
) {
    let cancel = CancelSignal::new();
    loop {
        tokio::select! {
            biased;
            () = tasks.stopped() => {
                cancel.cancel();
                return;
            }
            req = rx.recv() => match req {
                Some(req) => {
                    tasks.spawn(run_quick_action(
                        req,
                        cancel.clone(),
                        Arc::clone(&bus),
                        history.clone(),
                        Arc::clone(&sub_action_registry),
                        integrations.clone(),
                        date_names.language(),
                    ));
                }
                None => return,
            },
        }
    }
}

async fn run_quick_action(
    req: QuickActionRequest,
    cancel: CancelSignal,
    bus: Arc<EventBus>,
    history: RunHistoryWriter,
    sub_action_registry: Arc<SubActionRegistry>,
    integrations: IntegrationGate,
    language: NamesLanguage,
) {
    let publisher: Arc<dyn EventPublisher> = Arc::clone(&bus) as Arc<dyn EventPublisher>;
    let run_event = SubActionRun {
        step_index: 0,
        kind: req.step.kind_id.clone(),
    }
    .into_event(EventSource::Core, req.caused_by);
    let run_event_id = run_event.id;
    let _step_lineage = bus.publish_held(run_event);
    let data_origin = bus.data_origin_of(run_event_id);

    let stack = ArgStack::new().with_names_language(language);
    let executor = GatedLeafExecutor::new(integrations.clone(), cancel.clone());
    let run_ctx = RunContext {
        arg_stack: &stack,
        index: 0,
        parent_event_id: run_event_id,
        publisher: publisher.as_ref(),
        executor: &executor,
        cancel,
        control: ControlCell::new(),
        telemetry: TelemetrySink::new(),
    };

    let started_at = OffsetDateTime::now_utc();
    let (mut telemetry, produced_stack) = match sub_action_registry.get(&req.step.kind_id) {
        Some(runner) => {
            crate::chain::execute_step(
                &sub_action_registry,
                &integrations,
                runner,
                &req.step,
                &run_ctx,
            )
            .await
        }
        None => {
            warn!(
                "unknown sub-action kind_id: {} - skipping step",
                req.step.kind_id
            );
            (skipped_telemetry(0, &req.step.kind_id), None)
        }
    };
    let completed_at = OffsetDateTime::now_utc();

    telemetry.args_in = crate::chain::capture_args_in(&sub_action_registry, &req.step, &stack);
    telemetry.produced = match &produced_stack {
        Some(after) => crate::chain::capture_produced(&stack, after),
        None => ::std::collections::BTreeMap::new(),
    };

    crate::chain::publish_subaction_done(publisher.as_ref(), run_event_id, 0, &telemetry);

    bus.publish(
        QuickActionDone {
            kind: telemetry.kind.clone(),
            outcome: RunOutcome::from(&telemetry.outcome),
            label: req.label.clone(),
            builtin_id: req.builtin_id.clone(),
        }
        .into_event(EventSource::Core, Some(run_event_id)),
    );

    let run_outcome = match telemetry.outcome.failure_reason() {
        Some(reason) => ExecutionOutcome::Failed(reason),
        None => ExecutionOutcome::Success,
    };
    let reported = telemetry.outcome.clone();
    let ctx = ExecutionContext {
        action_id: ActionId::new(),
        metadata: ExecutionMetadata::QuickAction {
            builtin_id: req.builtin_id.clone(),
            label: req.label.clone(),
        },
        arg_stack_snapshot: stack.snapshot(),
        started_at,
        completed_at: Some(completed_at),
        telemetry: vec![telemetry],
        outcome: run_outcome,
        data_origin,
    };
    history.record(ctx, None);
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the requester may stop waiting for the reply"
    )]
    let _ = req.outcome.send(reported);
}

pub struct ActionEngineParts {
    pub bus: Arc<EventBus>,
    pub catalog: Arc<Catalog>,
    pub actions: Arc<dyn ActionRepo>,
    pub history: Arc<dyn HistoryRepo>,
    pub sub_action_registry: Arc<SubActionRegistry>,
    pub cancel_registry: Arc<ActionCancelRegistry>,
    pub date_names: DateNamesHandle,
    pub config: EngineTunables,
}

pub fn spawn_action_engine(parts: ActionEngineParts) -> ActionEngineHandle {
    ActionEngine::spawn(parts)
}
