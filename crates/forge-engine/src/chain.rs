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

#[cfg(test)]
mod tests {
    use forge_events::Event;
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_registry::{
        ConfigSpec, IntegerEditor, IntegerField, StepCatalogEntry, SubActionCategory,
        SubActionRunner, ValueBounds,
    };
    use forge_types::{
        IntegrationId, NamesLanguage, SubActionConfig, UserText, Variant,
        integration_disabled_message,
    };
    use time::OffsetDateTime;

    use rstest::rstest;

    use super::*;

    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn random_pick_action(kinds: &[&str]) -> Action {
        Action {
            id: forge_types::ActionId::new(),
            name: "pick".to_owned(),
            group: None,
            queue_id: forge_types::DEFAULT_QUEUE_ID,
            enabled: true,
            concurrent: false,
            bypass_pause: false,
            execution_mode: ExecutionMode::RandomPick,
            description: None,
            sub_actions: kinds
                .iter()
                .map(|kind| SubActionStep {
                    kind_id: (*kind).to_owned(),
                    config: Default::default(),
                    enabled: true,
                    continue_on_error: false,
                    condition: None,
                    label: None,
                })
                .collect(),
        }
    }

    struct ScriptedRunner {
        id: String,
        outcome: SubActionOutcome,
        set_binding: Option<(String, Variant)>,
        observed: Arc<Mutex<Vec<BTreeMap<String, Variant>>>>,
        cancel_on_run: Option<CancelSignal>,
        runs: Arc<AtomicUsize>,
        spec: Option<ConfigSpec>,
        seen_running: Arc<Mutex<Vec<Option<RunningAction>>>>,
    }

    fn scripted(id: &str, outcome: SubActionOutcome) -> ScriptedRunner {
        ScriptedRunner {
            id: id.to_owned(),
            outcome,
            set_binding: None,
            observed: Arc::new(Mutex::new(Vec::new())),
            cancel_on_run: None,
            runs: Arc::new(AtomicUsize::new(0)),
            spec: None,
            seen_running: Arc::new(Mutex::new(Vec::new())),
        }
    }

    impl StepCatalogEntry for ScriptedRunner {
        fn category(&self) -> SubActionCategory {
            SubActionCategory::Util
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

    #[async_trait]
    impl SubActionRunner for ScriptedRunner {
        fn id(&self) -> &str {
            &self.id
        }
        fn config_spec(&self) -> Option<ConfigSpec> {
            self.spec
        }
        async fn execute(
            &self,
            _config: &SubActionConfig,
            ctx: &RunContext<'_>,
        ) -> (SubActionTelemetry, Option<ArgStack>) {
            self.runs.fetch_add(1, Ordering::Relaxed);
            self.observed.lock().unwrap().push(ctx.arg_stack.snapshot());
            self.seen_running
                .lock()
                .unwrap()
                .push(ctx.executor.running_action());
            if let Some(c) = &self.cancel_on_run {
                c.cancel();
            }
            let updated = self
                .set_binding
                .as_ref()
                .map(|(k, v)| ctx.arg_stack.clone().set(k.clone(), v.clone()));
            let tel = SubActionTelemetry {
                position: forge_types::StepPosition::TopLevel(ctx.index),
                kind: self.id.clone(),
                started_at: OffsetDateTime::now_utc(),
                duration_ms: 0,
                outcome: self.outcome.clone(),
                args_in: BTreeMap::new(),
                produced: BTreeMap::new(),
            };
            (tel, updated)
        }
    }

    fn registry(runners: Vec<Box<dyn SubActionRunner>>) -> Arc<SubActionRegistry> {
        let mut reg = SubActionRegistry::new();
        for r in runners {
            reg.register(r).unwrap();
        }
        Arc::new(reg)
    }

    fn engine(reg: Arc<SubActionRegistry>, max_nesting_depth: u32) -> Arc<ChainEngine> {
        let config = EngineTunables {
            max_nesting_depth,
            ..Default::default()
        };
        let gate = Arc::new(ConditionGate::new(&config));
        Arc::new(ChainEngine::new(
            reg,
            null_bus(),
            gate,
            forge_bus::DateNamesHandle::default(),
            config,
        ))
    }

    fn step(kind: &str) -> SubActionStep {
        SubActionStep {
            kind_id: kind.to_owned(),
            config: BTreeMap::new(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }
    }

    fn flagged_step(kind: &str) -> SubActionStep {
        SubActionStep {
            continue_on_error: true,
            ..step(kind)
        }
    }

    fn disabled_step(kind: &str) -> SubActionStep {
        SubActionStep {
            enabled: false,
            ..step(kind)
        }
    }

    fn step_if(kind: &str, condition: &str) -> SubActionStep {
        SubActionStep {
            condition: Some(condition.to_owned()),
            ..step(kind)
        }
    }

    fn capturing_engine(
        reg: Arc<SubActionRegistry>,
        max_nesting_depth: u32,
    ) -> (Arc<ChainEngine>, Arc<EventBus>) {
        let events = null_bus();
        let config = EngineTunables {
            max_nesting_depth,
            ..Default::default()
        };
        let gate = Arc::new(ConditionGate::new(&config));
        let eng = Arc::new(ChainEngine::new(
            reg,
            Arc::clone(&events),
            gate,
            forge_bus::DateNamesHandle::default(),
            config,
        ));
        (eng, events)
    }

    fn null_bus() -> Arc<EventBus> {
        EventBus::new(
            Arc::new(forge_bus::NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        )
    }

    fn published(bus: &EventBus) -> Vec<Event> {
        let mut events = bus.recent(usize::MAX);
        events.reverse();
        events
    }

    fn done_events(events: &EventBus) -> Vec<(usize, String, Option<EventId>)> {
        published(events)
            .iter()
            .filter(|e| e.kind == "subaction.done")
            .map(|e| {
                let idx = e.payload["step_index"].as_u64().unwrap() as usize;
                let outcome = e.payload["outcome"].as_str().unwrap().to_owned();
                (idx, outcome, e.caused_by)
            })
            .collect()
    }

    fn run_ids(events: &EventBus) -> BTreeMap<usize, EventId> {
        published(events)
            .iter()
            .filter(|e| e.kind == "subaction.run")
            .map(|e| (e.payload["step_index"].as_u64().unwrap() as usize, e.id))
            .collect()
    }

    struct LanguageProbe {
        id: &'static str,
        date_names: forge_bus::DateNamesHandle,
        switch_to: NamesLanguage,
        seen: Arc<Mutex<Vec<NamesLanguage>>>,
    }

    impl StepCatalogEntry for LanguageProbe {
        fn category(&self) -> SubActionCategory {
            SubActionCategory::Util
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

    #[async_trait]
    impl SubActionRunner for LanguageProbe {
        fn id(&self) -> &str {
            self.id
        }
        async fn execute(
            &self,
            _config: &SubActionConfig,
            ctx: &RunContext<'_>,
        ) -> (SubActionTelemetry, Option<ArgStack>) {
            self.seen
                .lock()
                .unwrap()
                .push(ctx.arg_stack.names_language());
            self.date_names.set_language(self.switch_to);
            let tel = SubActionTelemetry {
                position: forge_types::StepPosition::TopLevel(ctx.index),
                kind: self.id.to_owned(),
                started_at: OffsetDateTime::now_utc(),
                duration_ms: 0,
                outcome: SubActionOutcome::Success,
                args_in: BTreeMap::new(),
                produced: BTreeMap::new(),
            };
            (tel, Some(ArgStack::new()))
        }
    }

    const LIMIT: IntegerField = IntegerField {
        key: "limit",
        label: "Limit",
        editor: IntegerEditor::Number,
        default: 1,
        bounds: ValueBounds {
            min: Some(1),
            max: Some(5),
        },
    };

    fn invalid_limit_failure() -> UserText {
        forge_registry::ConfigProblem::field(
            "limit",
            forge_registry::ConfigReason::OutOfRange(ValueBounds::between(1, 5)),
        )
        .message(|keys| forge_types::MessageArg::StepFields {
            kind: "cfg.limited".to_owned(),
            keys: keys.to_vec(),
        })
        .into()
    }

    fn limited(id: &str) -> ScriptedRunner {
        ScriptedRunner {
            spec: Some(ConfigSpec::new(&[&LIMIT])),
            ..scripted(id, SubActionOutcome::Success)
        }
    }

    fn with_limit(step: SubActionStep, limit: Variant) -> SubActionStep {
        SubActionStep {
            config: BTreeMap::from([("limit".to_owned(), limit)]),
            ..step
        }
    }

    fn twitch_owned_registry(
        twitch_runs: &Arc<AtomicUsize>,
        core_runs: &Arc<AtomicUsize>,
    ) -> Arc<SubActionRegistry> {
        let mut owned = scripted("twitch.step", SubActionOutcome::Success);
        owned.runs = Arc::clone(twitch_runs);
        let mut core = scripted("core.after", SubActionOutcome::Success);
        core.runs = Arc::clone(core_runs);
        let mut reg = SubActionRegistry::new();
        reg.owned_by(IntegrationId::from_static("twitch"))
            .register(Box::new(owned))
            .unwrap();
        reg.register(Box::new(core)).unwrap();
        Arc::new(reg)
    }

    const TARGETED_KIND: &str = "test.targeted";
    const TARGET_KEY: &str = "target";

    #[derive(Clone, Default)]
    struct TargetedRunner {
        runs: Arc<AtomicUsize>,
        chat_available: Arc<Mutex<Vec<Option<bool>>>>,
    }

    impl StepCatalogEntry for TargetedRunner {
        fn category(&self) -> SubActionCategory {
            SubActionCategory::Chat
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

    #[async_trait]
    impl SubActionRunner for TargetedRunner {
        fn id(&self) -> &str {
            TARGETED_KIND
        }
        fn targeted_integration(
            &self,
            config: &SubActionConfig,
            arg_stack: &ArgStack,
        ) -> Option<IntegrationId> {
            let Some(Variant::String(target)) = config.get(TARGET_KEY) else {
                return None;
            };
            let target = arg_stack.interpolate(target);
            (!target.is_empty()).then(|| IntegrationId::new(target))
        }
        async fn execute(
            &self,
            _config: &SubActionConfig,
            ctx: &RunContext<'_>,
        ) -> (SubActionTelemetry, Option<ArgStack>) {
            self.runs.fetch_add(1, Ordering::Relaxed);
            self.chat_available.lock().unwrap().push(
                ctx.executor
                    .integration_availability()
                    .map(|integrations| integrations.any_chat_platform_enabled()),
            );
            (StepTimer::start(ctx, TARGETED_KIND).success(), None)
        }
    }

    fn targeted_engine() -> (Arc<ChainEngine>, TargetedRunner) {
        let runner = TargetedRunner::default();
        (engine(registry(vec![Box::new(runner.clone())]), 8), runner)
    }

    fn targeted_at(target: &str) -> SubActionStep {
        SubActionStep {
            config: BTreeMap::from([(TARGET_KEY.to_owned(), Variant::String(target.to_owned()))]),
            ..step(TARGETED_KIND)
        }
    }

    async fn run_sequential(
        eng: &Arc<ChainEngine>,
        steps: &[SubActionStep],
        arg_stack: &ArgStack,
        parent_event_id: EventId,
        cancel: &CancelSignal,
    ) -> ChainRun {
        let scope = eng.root_scope(cancel.clone());
        eng.drive_sequential(steps, arg_stack, parent_event_id, &scope)
            .await
    }

    async fn run_steps(eng: &Arc<ChainEngine>, steps: &[SubActionStep]) -> ChainRun {
        run_sequential(
            eng,
            steps,
            &ArgStack::new(),
            EventId::new(),
            &CancelSignal::new(),
        )
        .await
    }

    fn counted(id: &str, outcome: SubActionOutcome) -> (ScriptedRunner, Arc<AtomicUsize>) {
        let runner = scripted(id, outcome);
        let runs = Arc::clone(&runner.runs);
        (runner, runs)
    }

    fn failed(text: &str) -> SubActionOutcome {
        SubActionOutcome::Failed(forge_types::VerbatimText::new(text).into())
    }

    fn outcomes(run: &ChainRun) -> Vec<SubActionOutcome> {
        run.telemetry
            .iter()
            .map(|row| row.outcome.clone())
            .collect()
    }

    fn is_skipped_with(outcome: &SubActionOutcome, code: &str) -> bool {
        matches!(outcome, SubActionOutcome::Skipped(m) if m.code_or_text() == code)
    }

    mod random_pick {
        use super::*;

        fn draws(action: &Action) -> Vec<Vec<SubActionStep>> {
            let mut rng = StdRng::seed_from_u64(7);
            (0..64).map(|_| pick_steps_with(action, &mut rng)).collect()
        }

        #[test]
        fn picks_one_step_per_draw() {
            let action = random_pick_action(&["step.a", "step.b", "step.c"]);

            assert!(draws(&action).iter().all(|picked| picked.len() == 1));
        }

        #[test]
        fn reaches_every_step_over_draws() {
            let action = random_pick_action(&["step.a", "step.b", "step.c"]);

            let reached: std::collections::BTreeSet<_> = draws(&action)
                .into_iter()
                .flatten()
                .map(|step| step.kind_id)
                .collect();

            assert_eq!(
                reached.into_iter().collect::<Vec<_>>(),
                vec!["step.a", "step.b", "step.c"]
            );
        }

        #[test]
        fn sequential_mode_keeps_every_step() {
            let action = Action {
                execution_mode: ExecutionMode::Sequential,
                ..random_pick_action(&["step.a", "step.b", "step.c"])
            };

            assert_eq!(
                pick_steps_with(&action, &mut StdRng::seed_from_u64(7)).len(),
                3
            );
        }

        #[test]
        fn picks_nothing_without_steps() {
            let action = random_pick_action(&[]);

            assert!(pick_steps_with(&action, &mut StdRng::seed_from_u64(7)).is_empty());
        }
    }

    mod names_language {
        use super::*;

        #[tokio::test]
        async fn every_step_reads_language_current_when_it_starts() {
            let date_names = forge_bus::DateNamesHandle::new(NamesLanguage::En);
            let seen = Arc::new(Mutex::new(Vec::new()));
            let probe = |id, switch_to| -> Box<dyn SubActionRunner> {
                Box::new(LanguageProbe {
                    id,
                    date_names: date_names.clone(),
                    switch_to,
                    seen: Arc::clone(&seen),
                })
            };
            let reg = registry(vec![
                probe("lang.first", NamesLanguage::Uk),
                probe("lang.second", NamesLanguage::Uk),
            ]);
            let config = EngineTunables::default();
            let gate = Arc::new(ConditionGate::new(&config));
            let eng = Arc::new(ChainEngine::new(
                reg,
                null_bus(),
                gate,
                date_names.clone(),
                config,
            ));
            let started_in_other_language = ArgStack::new().with_names_language(NamesLanguage::Uk);

            run_sequential(
                &eng,
                &[step("lang.first"), step("lang.second")],
                &started_in_other_language,
                EventId::new(),
                &CancelSignal::new(),
            )
            .await;

            assert_eq!(
                *seen.lock().unwrap(),
                [NamesLanguage::En, NamesLanguage::Uk]
            );
        }
    }

    mod child_chain {
        use super::*;

        async fn enter_child_chain(max_depth: u32) -> Result<ChildChainOutcome, RegistryError> {
            let reg = registry(vec![Box::new(scripted("d.ok", SubActionOutcome::Success))]);
            let eng = engine(reg, max_depth);
            let scope = eng.root_scope(CancelSignal::new());
            scope
                .run_child_chain(&[step("d.ok")], &ArgStack::new(), EventId::new())
                .await
        }

        #[rstest]
        #[case::depth_one(1)]
        #[case::depth_four(4)]
        #[tokio::test]
        async fn completes_within_depth_bound(#[case] max_depth: u32) {
            let outcome = enter_child_chain(max_depth).await.unwrap();

            assert_eq!(outcome.signal, ChainSignal::Completed);
        }

        #[tokio::test]
        async fn refuses_entry_past_depth_bound() {
            let result = enter_child_chain(0).await;

            assert!(matches!(result, Err(RegistryError::DepthExceeded(1))));
        }
    }

    mod cancellation {
        use super::*;

        #[tokio::test]
        async fn pre_cancelled_signal_aborts_before_any_step_runs() {
            let (runner, runs) = counted("seq.ok", SubActionOutcome::Success);
            let eng = engine(registry(vec![Box::new(runner)]), 8);
            let cancel = CancelSignal::new();
            cancel.cancel();

            let run = run_sequential(
                &eng,
                &[step("seq.ok")],
                &ArgStack::new(),
                EventId::new(),
                &cancel,
            )
            .await;

            assert_eq!(
                (
                    run.signal,
                    run.telemetry.len(),
                    runs.load(Ordering::Relaxed)
                ),
                (ChainSignal::Aborted, 0, 0)
            );
        }

        #[tokio::test]
        async fn mid_chain_cancel_aborts_with_partial_telemetry() {
            let cancel = CancelSignal::new();
            let mut first = scripted("seq.first", SubActionOutcome::Success);
            first.cancel_on_run = Some(cancel.clone());
            let (second, downstream_runs) = counted("seq.second", SubActionOutcome::Success);
            let eng = engine(registry(vec![Box::new(first), Box::new(second)]), 8);

            let run = run_sequential(
                &eng,
                &[step("seq.first"), step("seq.second")],
                &ArgStack::new(),
                EventId::new(),
                &cancel,
            )
            .await;

            assert_eq!(
                (
                    run.signal,
                    run.telemetry
                        .iter()
                        .map(|row| row.kind.clone())
                        .collect::<Vec<_>>(),
                    downstream_runs.load(Ordering::Relaxed)
                ),
                (ChainSignal::Aborted, vec!["seq.first".to_owned()], 0)
            );
        }
    }

    mod sequential {
        use super::*;

        #[tokio::test]
        async fn step_failure_halts_chain_with_error_signal() {
            let (second, downstream_runs) = counted("seq.after", SubActionOutcome::Success);
            let eng = engine(
                registry(vec![
                    Box::new(scripted("seq.fail", failed("boom"))),
                    Box::new(second),
                ]),
                8,
            );

            let run = run_steps(&eng, &[step("seq.fail"), step("seq.after")]).await;

            assert_eq!(
                (
                    run.signal.clone(),
                    outcomes(&run),
                    downstream_runs.load(Ordering::Relaxed)
                ),
                (
                    ChainSignal::Error(forge_types::VerbatimText::new("boom").into()),
                    vec![failed("boom")],
                    0
                )
            );
        }

        #[tokio::test]
        async fn skips_unknown_kind_without_failing_chain() {
            let eng = engine(
                registry(vec![Box::new(scripted(
                    "seq.known",
                    SubActionOutcome::Success,
                ))]),
                8,
            );

            let run = run_steps(&eng, &[step("seq.missing"), step("seq.known")]).await;

            assert_eq!(run.signal, ChainSignal::Completed);
            assert!(matches!(
                outcomes(&run).as_slice(),
                [SubActionOutcome::Skipped(_), SubActionOutcome::Success]
            ));
        }

        async fn producer_then_consumer() -> (ChainRun, Vec<BTreeMap<String, Variant>>) {
            let observed = Arc::new(Mutex::new(Vec::new()));
            let mut producer = scripted("seq.producer", SubActionOutcome::Success);
            producer.set_binding = Some(("token".to_owned(), Variant::Int(7)));
            let mut consumer = scripted("seq.consumer", SubActionOutcome::Success);
            consumer.observed = Arc::clone(&observed);
            let eng = engine(registry(vec![Box::new(producer), Box::new(consumer)]), 8);

            let run = run_steps(&eng, &[step("seq.producer"), step("seq.consumer")]).await;

            let seen = observed.lock().unwrap().clone();
            (run, seen)
        }

        #[tokio::test]
        async fn next_step_sees_updated_arg_stack() {
            let (_, seen) = producer_then_consumer().await;

            assert_eq!(
                seen.iter()
                    .map(|stack| stack.get("token").cloned())
                    .collect::<Vec<_>>(),
                [Some(Variant::Int(7))]
            );
        }

        #[tokio::test]
        async fn run_returns_updated_arg_stack() {
            let (run, _) = producer_then_consumer().await;

            assert_eq!(run.arg_stack.get("token"), Some(&Variant::Int(7)));
        }

        #[tokio::test]
        async fn records_disabled_step_as_skipped_at_real_index_without_running_it() {
            let (mid, runs) = counted("seq.disabled", SubActionOutcome::Success);
            let eng = engine(
                registry(vec![
                    Box::new(scripted("seq.before", SubActionOutcome::Success)),
                    Box::new(mid),
                    Box::new(scripted("seq.after", SubActionOutcome::Success)),
                ]),
                8,
            );

            let run = run_steps(
                &eng,
                &[
                    step("seq.before"),
                    disabled_step("seq.disabled"),
                    step("seq.after"),
                ],
            )
            .await;

            let skipped = &run.telemetry[1];
            assert_eq!(
                (
                    skipped.position.top_level(),
                    skipped.kind.as_str(),
                    is_skipped_with(&skipped.outcome, "core.step_disabled"),
                    runs.load(Ordering::Relaxed),
                ),
                (Some(1), "seq.disabled", true, 0)
            );
        }

        #[tokio::test]
        async fn unflagged_failure_after_flagged_one_still_halts() {
            let (third, third_runs) = counted("seq.tail", SubActionOutcome::Success);
            let eng = engine(
                registry(vec![
                    Box::new(scripted("seq.flagfail", failed("tolerated"))),
                    Box::new(scripted("seq.hardfail", failed("halt"))),
                    Box::new(third),
                ]),
                8,
            );

            let run = run_steps(
                &eng,
                &[
                    flagged_step("seq.flagfail"),
                    step("seq.hardfail"),
                    step("seq.tail"),
                ],
            )
            .await;

            assert_eq!(
                (run.signal, third_runs.load(Ordering::Relaxed)),
                (
                    ChainSignal::Error(forge_types::VerbatimText::new("halt").into()),
                    0
                )
            );
        }

        struct ConfigProbe {
            seen: Arc<Mutex<Option<SubActionConfig>>>,
        }

        impl StepCatalogEntry for ConfigProbe {
            fn category(&self) -> SubActionCategory {
                SubActionCategory::Util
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

        #[async_trait]
        impl SubActionRunner for ConfigProbe {
            fn id(&self) -> &str {
                "cfg.probe"
            }
            fn default_config(&self) -> SubActionConfig {
                BTreeMap::from([
                    ("a".to_owned(), Variant::Int(1)),
                    ("b".to_owned(), Variant::Int(2)),
                ])
            }
            async fn execute(
                &self,
                config: &SubActionConfig,
                ctx: &RunContext<'_>,
            ) -> (SubActionTelemetry, Option<ArgStack>) {
                *self.seen.lock().unwrap() = Some(config.clone());
                (StepTimer::start(ctx, "cfg.probe").success(), None)
            }
        }

        #[tokio::test]
        async fn runner_sees_step_config_merged_over_its_defaults() {
            let seen = Arc::new(Mutex::new(None));
            let eng = engine(
                registry(vec![Box::new(ConfigProbe {
                    seen: Arc::clone(&seen),
                })]),
                8,
            );
            let overriding = SubActionStep {
                config: BTreeMap::from([("a".to_owned(), Variant::Int(99))]),
                ..step("cfg.probe")
            };

            run_steps(&eng, &[overriding]).await;

            let config = seen.lock().unwrap().clone().unwrap();
            assert_eq!(
                (config.get("a"), config.get("b")),
                (Some(&Variant::Int(99)), Some(&Variant::Int(2)))
            );
        }
    }

    mod continue_on_error {
        use super::*;

        type Scenario = (Arc<ChainEngine>, Vec<SubActionStep>, Arc<AtomicUsize>);

        fn flagged_step_failure() -> Scenario {
            let (after, after_runs) = counted("seq.after", SubActionOutcome::Success);
            let eng = engine(
                registry(vec![
                    Box::new(scripted("seq.flagfail", failed("boom"))),
                    Box::new(after),
                ]),
                8,
            );
            (
                eng,
                vec![flagged_step("seq.flagfail"), step("seq.after")],
                after_runs,
            )
        }

        fn flagged_invalid_config() -> Scenario {
            let (after, after_runs) = counted("cfg.after", SubActionOutcome::Success);
            let eng = engine(
                registry(vec![Box::new(limited("cfg.limited")), Box::new(after)]),
                8,
            );
            (
                eng,
                vec![
                    with_limit(flagged_step("cfg.limited"), Variant::Int(0)),
                    step("cfg.after"),
                ],
                after_runs,
            )
        }

        fn flagged_disabled_integration() -> Scenario {
            let twitch_runs = Arc::new(AtomicUsize::new(0));
            let core_runs = Arc::new(AtomicUsize::new(0));
            let eng = engine(twitch_owned_registry(&twitch_runs, &core_runs), 8);
            eng.integration_gate()
                .disable(IntegrationId::from_static("twitch"));
            (
                eng,
                vec![flagged_step("twitch.step"), step("core.after")],
                core_runs,
            )
        }

        #[rstest]
        #[case::step_failure(flagged_step_failure as fn() -> Scenario)]
        #[case::invalid_config(flagged_invalid_config as fn() -> Scenario)]
        #[case::disabled_integration(flagged_disabled_integration as fn() -> Scenario)]
        #[tokio::test]
        async fn carries_chain_past_flagged_step(#[case] scenario: fn() -> Scenario) {
            let (eng, steps, after_runs) = scenario();

            let run = run_steps(&eng, &steps).await;

            assert_eq!(
                (run.signal, after_runs.load(Ordering::Relaxed)),
                (ChainSignal::Completed, 1)
            );
        }

        #[tokio::test]
        async fn records_flagged_failure_as_failed_row() {
            let (eng, steps, _) = flagged_step_failure();

            let run = run_steps(&eng, &steps).await;

            assert_eq!(
                outcomes(&run),
                vec![failed("boom"), SubActionOutcome::Success]
            );
        }

        #[tokio::test]
        async fn records_invalid_config_failure_without_running_step() {
            let limited_runner = limited("cfg.limited");
            let limited_runs = Arc::clone(&limited_runner.runs);
            let eng = engine(registry(vec![Box::new(limited_runner)]), 8);

            let run = run_steps(
                &eng,
                &[with_limit(flagged_step("cfg.limited"), Variant::Int(0))],
            )
            .await;

            assert_eq!(
                (outcomes(&run), limited_runs.load(Ordering::Relaxed)),
                (vec![SubActionOutcome::Failed(invalid_limit_failure())], 0)
            );
        }

        #[tokio::test]
        async fn records_disabled_integration_outcome() {
            let (eng, steps, _) = flagged_disabled_integration();

            let run = run_steps(&eng, &steps).await;

            assert_eq!(
                run.telemetry[0].outcome,
                SubActionOutcome::IntegrationDisabled(IntegrationId::from_static("twitch"))
            );
        }
    }

    mod step_config {
        use super::*;

        #[tokio::test]
        async fn invalid_config_halts_chain_without_running_step() {
            let limited_runner = limited("cfg.limited");
            let limited_runs = Arc::clone(&limited_runner.runs);
            let (after, after_runs) = counted("cfg.after", SubActionOutcome::Success);
            let eng = engine(registry(vec![Box::new(limited_runner), Box::new(after)]), 8);

            let run = run_steps(
                &eng,
                &[
                    with_limit(step("cfg.limited"), Variant::Int(9)),
                    step("cfg.after"),
                ],
            )
            .await;

            assert_eq!(
                (
                    run.signal.clone(),
                    outcomes(&run),
                    limited_runs.load(Ordering::Relaxed),
                    after_runs.load(Ordering::Relaxed),
                ),
                (
                    ChainSignal::Error(invalid_limit_failure()),
                    vec![SubActionOutcome::Failed(invalid_limit_failure())],
                    0,
                    0,
                )
            );
        }

        #[rstest]
        #[case::in_bounds(3, SubActionOutcome::Success, 1)]
        #[case::out_of_bounds(6, SubActionOutcome::Failed(invalid_limit_failure()), 0)]
        #[tokio::test]
        async fn templated_config_is_checked_against_run_arguments(
            #[case] size: i64,
            #[case] outcome: SubActionOutcome,
            #[case] runs: usize,
        ) {
            let limited_runner = limited("cfg.limited");
            let limited_runs = Arc::clone(&limited_runner.runs);
            let eng = engine(registry(vec![Box::new(limited_runner)]), 8);

            let run = run_sequential(
                &eng,
                &[with_limit(
                    flagged_step("cfg.limited"),
                    Variant::String("%size%".to_owned()),
                )],
                &ArgStack::new().set("size".to_owned(), Variant::Int(size)),
                EventId::new(),
                &CancelSignal::new(),
            )
            .await;

            assert_eq!(
                (
                    run.telemetry[0].outcome.clone(),
                    limited_runs.load(Ordering::Relaxed)
                ),
                (outcome, runs)
            );
        }
    }

    mod subaction_done {
        use super::*;

        async fn mixed_outcome_events() -> Arc<EventBus> {
            let eng_reg = registry(vec![
                Box::new(scripted("d.ok", SubActionOutcome::Success)),
                Box::new(scripted("d.fail", failed("nope"))),
                Box::new(scripted("d.off", SubActionOutcome::Success)),
            ]);
            let (eng, events) = capturing_engine(eng_reg, 8);
            run_steps(
                &eng,
                &[step("d.ok"), flagged_step("d.fail"), disabled_step("d.off")],
            )
            .await;
            events
        }

        #[rstest]
        #[case::success(0, "success")]
        #[case::failed(1, "failed")]
        #[case::skipped(2, "skipped")]
        #[tokio::test]
        async fn publishes_outcome_string_of_step(#[case] index: usize, #[case] expected: &str) {
            let events = mixed_outcome_events().await;

            let outcome: Vec<_> = done_events(&events)
                .into_iter()
                .filter(|(idx, _, _)| *idx == index)
                .map(|(_, outcome, _)| outcome)
                .collect();
            assert_eq!(outcome, [expected]);
        }

        #[tokio::test]
        async fn failed_step_publishes_its_failure_message() {
            let events = mixed_outcome_events().await;

            let failed_msg = published(&events)
                .iter()
                .find(|e| e.kind == "subaction.done" && e.payload["outcome"] == "failed")
                .and_then(|e| e.payload["message"].as_str().map(str::to_owned));
            assert_eq!(failed_msg.as_deref(), Some("nope"));
        }

        async fn executed_then_disabled(parent: EventId) -> Arc<EventBus> {
            let (eng, events) = capturing_engine(
                registry(vec![
                    Box::new(scripted("l.ok", SubActionOutcome::Success)),
                    Box::new(scripted("l.off", SubActionOutcome::Success)),
                ]),
                8,
            );
            run_sequential(
                &eng,
                &[step("l.ok"), disabled_step("l.off")],
                &ArgStack::new(),
                parent,
                &CancelSignal::new(),
            )
            .await;
            events
        }

        fn cause_of_done(events: &EventBus, index: usize) -> Option<EventId> {
            done_events(events)
                .into_iter()
                .find(|(idx, _, _)| *idx == index)
                .and_then(|(_, _, caused_by)| caused_by)
        }

        #[tokio::test]
        async fn links_executed_step_to_its_run_event() {
            let events = executed_then_disabled(EventId::new()).await;

            assert_eq!(cause_of_done(&events, 0), run_ids(&events).get(&0).copied());
        }

        #[tokio::test]
        async fn links_disabled_step_to_parent_event() {
            let parent = EventId::new();
            let events = executed_then_disabled(parent).await;

            assert_eq!(cause_of_done(&events, 1), Some(parent));
        }

        #[tokio::test]
        async fn disabled_step_publishes_no_subaction_run() {
            let events = executed_then_disabled(EventId::new()).await;

            assert_eq!(run_ids(&events).into_keys().collect::<Vec<_>>(), [0]);
        }

        #[tokio::test]
        async fn coded_failure_publishes_code_as_message_with_coded_text() {
            let twitch = IntegrationId::from_static("twitch");
            let (eng, events) = capturing_engine(
                twitch_owned_registry(
                    &Arc::new(AtomicUsize::new(0)),
                    &Arc::new(AtomicUsize::new(0)),
                ),
                8,
            );
            eng.integration_gate().disable(twitch.clone());

            run_steps(&eng, &[step("twitch.step")]).await;

            let done = published(&events)
                .iter()
                .find(|e| e.kind == "subaction.done")
                .cloned()
                .unwrap();
            let text: UserText =
                serde_json::from_value(done.payload["message_text"].clone()).unwrap();
            assert_eq!(
                (done.payload["message"].as_str(), text),
                (
                    Some("common.integration_disabled"),
                    UserText::from(integration_disabled_message(&twitch))
                )
            );
        }
    }

    mod condition {
        use super::*;

        #[rstest]
        #[case::true_verdict(step_if("g.step", "1 == 1"), 1)]
        #[case::false_verdict(step_if("g.step", "1 == 2"), 0)]
        #[case::empty_condition(step_if("g.step", ""), 1)]
        #[case::blank_condition(step_if("g.step", "   "), 1)]
        #[case::no_condition(step("g.step"), 1)]
        #[tokio::test]
        async fn verdict_gates_step(#[case] gated: SubActionStep, #[case] expected_runs: usize) {
            let (runner, runs) = counted("g.step", SubActionOutcome::Success);
            let eng = engine(registry(vec![Box::new(runner)]), 8);

            run_steps(&eng, &[gated]).await;

            assert_eq!(runs.load(Ordering::Relaxed), expected_runs);
        }

        async fn false_condition_between_steps() -> (ChainRun, Arc<AtomicUsize>) {
            let (after, after_runs) = counted("c.after", SubActionOutcome::Success);
            let eng = engine(
                registry(vec![
                    Box::new(scripted("c.before", SubActionOutcome::Success)),
                    Box::new(scripted("c.gated", SubActionOutcome::Success)),
                    Box::new(after),
                ]),
                8,
            );
            let run = run_steps(
                &eng,
                &[
                    step("c.before"),
                    step_if("c.gated", "1 == 2"),
                    step("c.after"),
                ],
            )
            .await;
            (run, after_runs)
        }

        #[tokio::test]
        async fn false_verdict_skips_at_real_index_with_condition_code() {
            let (run, _) = false_condition_between_steps().await;

            let skipped = &run.telemetry[1];
            assert_eq!(
                (
                    skipped.position.top_level(),
                    skipped.kind.as_str(),
                    is_skipped_with(&skipped.outcome, "core.condition_not_met"),
                ),
                (Some(1), "c.gated", true)
            );
        }

        #[tokio::test]
        async fn later_step_runs_after_false_verdict() {
            let (run, after_runs) = false_condition_between_steps().await;

            assert_eq!(
                (run.signal, after_runs.load(Ordering::Relaxed)),
                (ChainSignal::Completed, 1)
            );
        }

        async fn eval_error_run(flagged: bool) -> (ChainRun, usize, usize) {
            let (gated, gated_runs) = counted("e.gated", SubActionOutcome::Success);
            let (after, after_runs) = counted("e.after", SubActionOutcome::Success);
            let eng = engine(registry(vec![Box::new(gated), Box::new(after)]), 8);
            let gated_step = SubActionStep {
                condition: Some("1 + 1".to_owned()),
                continue_on_error: flagged,
                ..step("e.gated")
            };
            let run = run_steps(&eng, &[gated_step, step("e.after")]).await;
            (
                run,
                gated_runs.load(Ordering::Relaxed),
                after_runs.load(Ordering::Relaxed),
            )
        }

        #[rstest]
        #[case::unflagged(false)]
        #[case::flagged(true)]
        #[tokio::test]
        async fn eval_error_fails_step_without_running_it(#[case] flagged: bool) {
            let (run, gated_runs, _) = eval_error_run(flagged).await;

            assert!(
                matches!(&run.telemetry[0].outcome, SubActionOutcome::Failed(m) if m.code_or_text() == "core.condition_failed"),
                "{:?}",
                run.telemetry[0].outcome
            );
            assert_eq!(gated_runs, 0);
        }

        #[tokio::test]
        async fn eval_error_halts_unflagged_chain() {
            let (run, _, after_runs) = eval_error_run(false).await;

            assert!(
                matches!(&run.signal, ChainSignal::Error(m) if m.code_or_text() == "core.condition_failed"),
                "{:?}",
                run.signal
            );
            assert_eq!(after_runs, 0);
        }

        #[tokio::test]
        async fn eval_error_on_flagged_step_lets_chain_complete() {
            let (run, _, after_runs) = eval_error_run(true).await;

            assert_eq!((run.signal, after_runs), (ChainSignal::Completed, 1));
        }

        #[rstest]
        #[case::matching_value(7, 1)]
        #[case::other_value(3, 0)]
        #[tokio::test]
        async fn is_interpolated_against_scope_before_evaluation(
            #[case] produced: i64,
            #[case] expected_runs: usize,
        ) {
            let mut producer = scripted("s.producer", SubActionOutcome::Success);
            producer.set_binding = Some(("n".to_owned(), Variant::Int(produced)));
            let (gated, gated_runs) = counted("s.gated", SubActionOutcome::Success);
            let eng = engine(registry(vec![Box::new(producer), Box::new(gated)]), 8);

            run_steps(&eng, &[step("s.producer"), step_if("s.gated", "%n% == 7")]).await;

            assert_eq!(gated_runs.load(Ordering::Relaxed), expected_runs);
        }
    }

    mod integration_gate {
        use super::*;

        struct DisabledTwitchRun {
            run: ChainRun,
            twitch_runs: usize,
            core_runs: usize,
            events: Arc<EventBus>,
        }

        async fn disabled_twitch_run() -> DisabledTwitchRun {
            let twitch_runs = Arc::new(AtomicUsize::new(0));
            let core_runs = Arc::new(AtomicUsize::new(0));
            let (eng, events) =
                capturing_engine(twitch_owned_registry(&twitch_runs, &core_runs), 8);
            eng.integration_gate()
                .disable(IntegrationId::from_static("twitch"));
            let run = run_steps(&eng, &[step("twitch.step"), step("core.after")]).await;
            DisabledTwitchRun {
                run,
                twitch_runs: twitch_runs.load(Ordering::Relaxed),
                core_runs: core_runs.load(Ordering::Relaxed),
                events,
            }
        }

        #[tokio::test]
        async fn disabled_integration_step_fails_chain_naming_integration() {
            let outcome = disabled_twitch_run().await;

            assert_eq!(
                outcome.run.signal,
                ChainSignal::Error(UserText::from(integration_disabled_message(
                    &IntegrationId::from_static("twitch")
                )))
            );
        }

        #[tokio::test]
        async fn disabled_integration_step_stops_chain_without_running() {
            let outcome = disabled_twitch_run().await;

            assert_eq!((outcome.twitch_runs, outcome.core_runs), (0, 0));
        }

        #[tokio::test]
        async fn disabled_integration_step_reports_failed_done_naming_integration() {
            let outcome = disabled_twitch_run().await;

            let done = published(&outcome.events)
                .iter()
                .find(|e| e.kind == "subaction.done")
                .cloned()
                .unwrap();
            assert_eq!(
                (&done.payload["outcome"], &done.payload["integration"]),
                (&json_str("failed"), &json_str("twitch"))
            );
        }

        fn json_str(value: &str) -> serde_json::Value {
            serde_json::Value::String(value.to_owned())
        }

        #[tokio::test]
        async fn step_aimed_by_argument_at_disabled_integration_fails_without_running() {
            let (eng, probe) = targeted_engine();
            eng.integration_gate()
                .disable(IntegrationId::from_static("kick"));
            let args =
                ArgStack::new().set("platform".to_owned(), Variant::String("kick".to_owned()));

            let run = run_sequential(
                &eng,
                &[targeted_at("%platform%")],
                &args,
                EventId::new(),
                &CancelSignal::new(),
            )
            .await;

            assert_eq!(
                (
                    run.telemetry[0].outcome.clone(),
                    probe.runs.load(Ordering::Relaxed)
                ),
                (
                    SubActionOutcome::IntegrationDisabled(IntegrationId::from_static("kick")),
                    0
                )
            );
        }

        #[tokio::test]
        async fn step_aimed_at_enabled_integration_runs_while_another_is_disabled() {
            let (eng, probe) = targeted_engine();
            eng.integration_gate()
                .disable(IntegrationId::from_static("twitch"));

            let run = run_steps(&eng, &[targeted_at("kick")]).await;

            assert_eq!(
                (run.signal, probe.runs.load(Ordering::Relaxed)),
                (ChainSignal::Completed, 1)
            );
        }

        #[rstest]
        #[case::every_chat_platform_disabled(&["twitch", "youtube", "kick"], false)]
        #[case::one_chat_platform_enabled(&["twitch", "youtube"], true)]
        #[tokio::test]
        async fn untargeted_step_sees_engine_gate_through_integration_availability(
            #[case] disabled: &[&'static str],
            #[case] any_chat_enabled: bool,
        ) {
            let (eng, probe) = targeted_engine();
            for platform in disabled {
                eng.integration_gate()
                    .disable(IntegrationId::from_static(platform));
            }

            run_steps(&eng, &[targeted_at("")]).await;

            assert_eq!(
                *probe.chat_available.lock().unwrap(),
                vec![Some(any_chat_enabled)]
            );
        }
    }

    mod step_telemetry {
        use super::*;
        use forge_registry::{CodeKind, CodeLanguage, FormField};

        struct CodeAndTextRunner;

        impl StepCatalogEntry for CodeAndTextRunner {
            fn category(&self) -> SubActionCategory {
                SubActionCategory::Util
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

        #[async_trait]
        impl SubActionRunner for CodeAndTextRunner {
            fn id(&self) -> &str {
                "s.code_and_text"
            }
            fn config_fields(&self) -> Vec<FormField> {
                vec![
                    FormField::Code {
                        key: "code",
                        label: "",
                        language: CodeLanguage::Rhai,
                        kind: CodeKind::Script,
                    },
                    FormField::Text {
                        key: "message",
                        label: "",
                        placeholder: "",
                    },
                ]
            }
            async fn execute(
                &self,
                _config: &SubActionConfig,
                _ctx: &RunContext<'_>,
            ) -> (SubActionTelemetry, Option<ArgStack>) {
                unreachable!("capture reads the declaration only")
            }
        }

        fn args_in(message: &str, scope: &ArgStack) -> BTreeMap<String, String> {
            let reg = registry(vec![Box::new(CodeAndTextRunner)]);
            let mut configured = step("s.code_and_text");
            configured.config = BTreeMap::from([
                ("code".to_owned(), Variant::String("secret()".to_owned())),
                ("message".to_owned(), Variant::String(message.to_owned())),
            ]);
            capture_args_in(&reg, &configured, scope)
        }

        #[test]
        fn args_in_hides_code_field() {
            let captured = args_in("hi", &ArgStack::new());

            assert!(!captured.contains_key("code"));
        }

        #[test]
        fn args_in_previews_text_interpolated_against_scope() {
            let scope = ArgStack::new().set("user".to_owned(), Variant::String("bob".to_owned()));

            let captured = args_in("hi %user%", &scope);

            assert_eq!(
                captured,
                BTreeMap::from([("message".to_owned(), "\"hi bob\"".to_owned())])
            );
        }

        #[test]
        fn produced_lists_only_bindings_step_changed() {
            let before = ArgStack::new().set("kept".to_owned(), Variant::Int(1));
            let after = before.clone().set("added".to_owned(), Variant::Int(2));

            let produced = capture_produced(&before, &after);

            assert_eq!(
                produced,
                BTreeMap::from([("added".to_owned(), "2".to_owned())])
            );
        }
    }

    mod running_action {
        use super::*;

        #[tokio::test]
        async fn step_sees_action_it_runs_in() {
            let runner = scripted("s.seen", SubActionOutcome::Success);
            let seen = Arc::clone(&runner.seen_running);
            let eng = engine(registry(vec![Box::new(runner)]), 8);
            let running = RunningAction {
                action_id: forge_types::ActionId::new(),
                start_event_id: EventId::new(),
                trigger_event_id: EventId::new(),
                rehearsal: None,
            };

            eng.run_action(
                running,
                &[step("s.seen")],
                &ArgStack::new(),
                &CancelSignal::new(),
            )
            .await;

            assert_eq!(*seen.lock().unwrap(), vec![Some(running)]);
        }
    }
}
