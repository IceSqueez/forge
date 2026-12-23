use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{
    EventPublisher, EventSource, RunOutcome, SubActionDone, SubActionRun, TypedEvent,
};
use forge_registry::{
    CancelSignal, ChainExecutor, ChainSignal, ChildChainOutcome, ControlCell, ControlSignal,
    Interpolation, RegistryError, RunContext, RunningAction, StepTimer, SubActionRegistry,
    SubActionRunner, TelemetrySink, effective_config, validate_declared_config,
};
use forge_types::{
    Action, ArgStack, EventId, ExecutionMode, IntegrationAvailability, SubActionOutcome,
    SubActionStep, SubActionTelemetry, UserText, Variant, variant_preview,
};
use rand::RngExt;
use std::collections::BTreeMap;
use time::OffsetDateTime;
use tracing::warn;

use crate::EngineTunables;
use crate::condition::ConditionGate;
use crate::engine_messages;
use forge_bus::DateNamesHandle;
use forge_bus::EventBus;
use forge_integration_lifecycle::{IntegrationGate, run_gated_step, step_owner};

fn unstarted_step_telemetry(
    index: usize,
    kind_id: &str,
    outcome: SubActionOutcome,
) -> SubActionTelemetry {
    SubActionTelemetry {
        args_in: BTreeMap::new(),
        produced: BTreeMap::new(),
        position: forge_types::StepPosition::TopLevel(index),
        kind: kind_id.to_owned(),
        started_at: OffsetDateTime::now_utc(),
        duration_ms: 0,
        outcome,
    }
}

pub(crate) fn skipped_telemetry(index: usize, kind_id: &str) -> SubActionTelemetry {
    unstarted_step_telemetry(
        index,
        kind_id,
        SubActionOutcome::Skipped(engine_messages::unknown_step_kind(kind_id).into()),
    )
}

fn disabled_telemetry(index: usize, kind_id: &str) -> SubActionTelemetry {
    unstarted_step_telemetry(
        index,
        kind_id,
        SubActionOutcome::Skipped(engine_messages::step_disabled().into()),
    )
}

fn condition_skipped_telemetry(index: usize, kind_id: &str) -> SubActionTelemetry {
    unstarted_step_telemetry(
        index,
        kind_id,
        SubActionOutcome::Skipped(engine_messages::condition_not_met().into()),
    )
}

fn condition_failed_telemetry(
    index: usize,
    kind_id: &str,
    message: UserText,
) -> SubActionTelemetry {
    unstarted_step_telemetry(index, kind_id, SubActionOutcome::Failed(message))
}

pub(crate) fn capture_args_in(
    registry: &SubActionRegistry,
    step: &SubActionStep,
    scope: &ArgStack,
) -> BTreeMap<String, String> {
    let Some(runner) = registry.get(&step.kind_id) else {
        return BTreeMap::new();
    };
    let hidden: Vec<&str> = runner
        .config_fields()
        .iter()
        .filter_map(|field| match field {
            forge_registry::FormField::SubChain { key, .. }
            | forge_registry::FormField::Code { key, .. } => Some(*key),
            _ => None,
        })
        .collect();
    let resolved = effective_config(&runner.default_config(), &step.config);
    let mut captured = BTreeMap::new();
    for (key, value) in &resolved {
        if hidden.contains(&key.as_str()) {
            continue;
        }
        let preview = match value {
            Variant::String(text) => {
                let interpolated = scope.interpolate(text);
                if interpolated.is_empty() {
                    continue;
                }
                variant_preview(&Variant::String(interpolated))
            }
            other => variant_preview(other),
        };
        captured.insert(key.clone(), preview);
    }
    captured
}

pub(crate) fn capture_produced(before: &ArgStack, after: &ArgStack) -> BTreeMap<String, String> {
    let mut produced = BTreeMap::new();
    for (name, value) in after.snapshot() {
        if before.get(&name) != Some(&value) {
            produced.insert(name, variant_preview(&value));
        }
    }
    produced
}

pub(crate) fn publish_subaction_done(
    publisher: &dyn EventPublisher,
    caused_by: EventId,
    step_index: usize,
    telemetry: &SubActionTelemetry,
) {
    let message = match &telemetry.outcome {
        SubActionOutcome::Success => None,
        SubActionOutcome::Skipped(m) => Some(m.clone()),
        SubActionOutcome::Failed(_) | SubActionOutcome::IntegrationDisabled(_) => {
            telemetry.outcome.failure_reason()
        }
    };
    let integration = match &telemetry.outcome {
        SubActionOutcome::IntegrationDisabled(integration) => Some(integration.as_str().to_owned()),
        _ => None,
    };
    SubActionDone {
        step_index,
        kind: telemetry.kind.clone(),
        outcome: RunOutcome::from(&telemetry.outcome),
        duration_ms: telemetry.duration_ms,
        message: message.as_ref().map(UserText::code_or_text),
        message_text: message,
        integration,
    }
    .publish(publisher, EventSource::Core, Some(caused_by));
}

pub(crate) async fn execute_step(
    registry: &SubActionRegistry,
    integrations: &IntegrationGate,
    runner: &dyn SubActionRunner,
    step: &SubActionStep,
    ctx: &RunContext<'_>,
) -> (SubActionTelemetry, Option<ArgStack>) {
    let resolved = effective_config(&runner.default_config(), &step.config);
    if let Err(problem) =
        validate_declared_config(runner, &resolved, Interpolation::Against(ctx.arg_stack))
    {
        return (
            StepTimer::start(ctx, &step.kind_id).invalid_config(&problem),
            None,
        );
    }
    let owner = step_owner(registry, runner, &step.kind_id, &resolved, ctx.arg_stack);
    run_gated_step(
        integrations,
        owner.as_ref(),
        ctx,
        &step.kind_id,
        runner.execute(&resolved, ctx),
    )
    .await
}

pub fn pick_steps(action: &Action) -> Vec<SubActionStep> {
    pick_steps_with(action, &mut rand::rng())
}

fn pick_steps_with(action: &Action, rng: &mut impl RngExt) -> Vec<SubActionStep> {
    if action.execution_mode == ExecutionMode::RandomPick && !action.sub_actions.is_empty() {
        let idx = rng.random_range(0..action.sub_actions.len());
        return vec![action.sub_actions[idx].clone()];
    }
    action.sub_actions.clone()
}

pub struct ChainEngine {
    registry: Arc<SubActionRegistry>,
    bus: Arc<EventBus>,
    gate: Arc<ConditionGate>,
    integrations: IntegrationGate,
    date_names: DateNamesHandle,
    config: EngineTunables,
}

enum ConditionVerdict {
    Run,
    Skip,
    Fail(UserText),
}

pub struct ChainRun {
    pub signal: ChainSignal,
    pub arg_stack: ArgStack,
    pub telemetry: Vec<SubActionTelemetry>,
}

impl ChainEngine {
    pub fn new(
        registry: Arc<SubActionRegistry>,
        bus: Arc<EventBus>,
        gate: Arc<ConditionGate>,
        date_names: DateNamesHandle,
        config: EngineTunables,
    ) -> Self {
        Self {
            registry,
            bus,
            gate,
            integrations: IntegrationGate::new(),
            date_names,
            config,
        }
    }

    pub fn integration_gate(&self) -> &IntegrationGate {
        &self.integrations
    }

    async fn check_condition(&self, step: &SubActionStep, scope: &ArgStack) -> ConditionVerdict {
        let Some(cond) = step.condition.as_deref() else {
            return ConditionVerdict::Run;
        };
        if cond.trim().is_empty() {
            return ConditionVerdict::Run;
        }
        match self.gate.evaluate_with_args(cond, scope).await {
            Ok(true) => ConditionVerdict::Run,
            Ok(false) => ConditionVerdict::Skip,
            Err(e) => ConditionVerdict::Fail(engine_messages::condition_failed(e).into()),
        }
    }

    pub fn root_scope(self: &Arc<Self>, cancel: CancelSignal) -> ChainScope {
        ChainScope {
            engine: Arc::clone(self),
            depth: 0,
            cancel,
            running: None,
        }
    }

    pub(crate) async fn run_action(
        self: &Arc<Self>,
        running: RunningAction,
        steps: &[SubActionStep],
        arg_stack: &ArgStack,
        cancel: &CancelSignal,
    ) -> ChainRun {
        let scope = ChainScope {
            running: Some(running),
            ..self.root_scope(cancel.clone())
        };
        self.drive_sequential(steps, arg_stack, running.start_event_id, &scope)
            .await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn run_sequential(
        self: &Arc<Self>,
        steps: &[SubActionStep],
        arg_stack: &ArgStack,
        parent_event_id: EventId,
        cancel: &CancelSignal,
    ) -> ChainRun {
        let scope = self.root_scope(cancel.clone());
        self.drive_sequential(steps, arg_stack, parent_event_id, &scope)
            .await
    }

    async fn drive_sequential(
        &self,
        steps: &[SubActionStep],
        arg_stack: &ArgStack,
        parent_event_id: EventId,
        executor: &dyn ChainExecutor,
    ) -> ChainRun {
        let drive = StepDrive {
            parent_event_id,
            executor,
            cancel: executor.cancel_signal(),
            control: ControlCell::new(),
            nested_sink: TelemetrySink::new(),
        };
        let mut current = arg_stack.clone();
        let mut telemetry = Vec::new();

        for (index, step) in steps.iter().enumerate() {
            current = current.with_names_language(self.date_names.language());
            if !step.enabled {
                let tel = disabled_telemetry(index, &step.kind_id);
                telemetry.push(self.unstarted_step(tel, index, step, &current, parent_event_id));
                continue;
            }
            if drive.cancel.is_cancelled() {
                return ChainRun {
                    signal: ChainSignal::Aborted,
                    arg_stack: current,
                    telemetry,
                };
            }

            match self.check_condition(step, &current).await {
                ConditionVerdict::Run => {}
                ConditionVerdict::Skip => {
                    let tel = condition_skipped_telemetry(index, &step.kind_id);
                    telemetry.push(self.unstarted_step(
                        tel,
                        index,
                        step,
                        &current,
                        parent_event_id,
                    ));
                    continue;
                }
                ConditionVerdict::Fail(msg) => {
                    let tel = condition_failed_telemetry(index, &step.kind_id, msg.clone());
                    telemetry.push(self.unstarted_step(
                        tel,
                        index,
                        step,
                        &current,
                        parent_event_id,
                    ));
                    if !step.continue_on_error {
                        return ChainRun {
                            signal: ChainSignal::Error(msg),
                            arg_stack: current,
                            telemetry,
                        };
                    }
                    continue;
                }
            }

            let failure = self
                .run_step(&drive, index, step, &mut current, &mut telemetry)
                .await;

            if let Some(msg) = failure
                && !step.continue_on_error
            {
                return ChainRun {
                    signal: ChainSignal::Error(msg),
                    arg_stack: current,
                    telemetry,
                };
            }

            if let Some(control_signal) = drive.control.take() {
                return ChainRun {
                    signal: match control_signal {
                        ControlSignal::Break => ChainSignal::Break,
                        ControlSignal::Continue => ChainSignal::Continue,
                        ControlSignal::Stop(mark) => ChainSignal::Stop(mark),
                    },
                    arg_stack: current,
                    telemetry,
                };
            }
        }

        ChainRun {
            signal: ChainSignal::Completed,
            arg_stack: current,
            telemetry,
        }
    }

    fn unstarted_step(
        &self,
        mut telemetry: SubActionTelemetry,
        index: usize,
        step: &SubActionStep,
        scope: &ArgStack,
        parent_event_id: EventId,
    ) -> SubActionTelemetry {
        telemetry.args_in = capture_args_in(&self.registry, step, scope);
        publish_subaction_done(self.bus.as_ref(), parent_event_id, index, &telemetry);
        telemetry
    }

    async fn run_step(
        &self,
        drive: &StepDrive<'_>,
        index: usize,
        step: &SubActionStep,
        current: &mut ArgStack,
        telemetry: &mut Vec<SubActionTelemetry>,
    ) -> Option<UserText> {
        let args_in = capture_args_in(&self.registry, step, current);

        let run_event = SubActionRun {
            step_index: index,
            kind: step.kind_id.clone(),
        }
        .into_event(EventSource::Core, Some(drive.parent_event_id));
        let run_event_id = run_event.id;
        let _step_lineage = self.bus.publish_held(run_event);

        let run_ctx = RunContext {
            arg_stack: current,
            index,
            parent_event_id: run_event_id,
            publisher: self.bus.as_ref(),
            executor: drive.executor,
            cancel: drive.cancel.clone(),
            control: drive.control.clone(),
            telemetry: drive.nested_sink.clone(),
        };

        let (mut tel, updated) = match self.registry.get(&step.kind_id) {
            Some(runner) => {
                execute_step(&self.registry, &self.integrations, runner, step, &run_ctx).await
            }
            None => {
                warn!(
                    "unknown sub-action kind_id: {} - skipping step",
                    step.kind_id
                );
                (skipped_telemetry(index, &step.kind_id), None)
            }
        };

        let nested = drive.nested_sink.drain();

        let produced = match &updated {
            Some(new_stack) => capture_produced(current, new_stack),
            None => BTreeMap::new(),
        };
        if let Some(new_stack) = updated {
            *current = new_stack;
        }

        tel.args_in = args_in;
        tel.produced = produced;
        publish_subaction_done(self.bus.as_ref(), run_event_id, index, &tel);

        let failure = tel.outcome.failure_reason();
        telemetry.push(tel);
        telemetry.extend(nested);
        failure
    }
}

struct StepDrive<'a> {
    parent_event_id: EventId,
    executor: &'a dyn ChainExecutor,
    cancel: CancelSignal,
    control: ControlCell,
    nested_sink: TelemetrySink,
}

pub struct ChainScope {
    engine: Arc<ChainEngine>,
    depth: u32,
    cancel: CancelSignal,
    running: Option<RunningAction>,
}

#[async_trait]
impl ChainExecutor for ChainScope {
    async fn run_child_chain(
        &self,
        steps: &[SubActionStep],
        arg_stack: &ArgStack,
        parent_event_id: EventId,
    ) -> Result<ChildChainOutcome, RegistryError> {
        let child_depth = self.depth + 1;
        if child_depth > self.engine.config.max_nesting_depth {
            return Err(RegistryError::DepthExceeded(child_depth));
        }

        let child_scope = ChainScope {
            engine: Arc::clone(&self.engine),
            depth: child_depth,
            cancel: self.cancel.clone(),
            running: self.running,
        };
        let run = self
            .engine
            .drive_sequential(steps, arg_stack, parent_event_id, &child_scope)
            .await;

        Ok(ChildChainOutcome {
            signal: run.signal,
            arg_stack: run.arg_stack,
            telemetry: run.telemetry,
        })
    }

    fn cancel_signal(&self) -> CancelSignal {
        self.cancel.clone()
    }

    fn integration_availability(&self) -> Option<Arc<dyn IntegrationAvailability>> {
        Some(Arc::new(self.engine.integrations.clone()))
    }

    fn running_action(&self) -> Option<RunningAction> {
        self.running
    }
}
