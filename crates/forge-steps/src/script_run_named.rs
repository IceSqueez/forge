use forge_registry::{StepCardDetail, card_text, card_variable};
use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use forge_events::{EventPublisher, EventSource, ScriptFailed, ScriptStarted, TypedEvent};
use forge_registry::SCRIPT_OPTIONS_KEY;
use forge_registry::{
    ConfigProblem, ConfigSpec, DynamicSelectField, ProducedVariable, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionIo, SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_script::{ScriptCapabilities, ScriptGlobals, ScriptSession};
use forge_storage::{
    ExecutionStatus, GlobalsRepo, SCRIPT_NAME_KEY, SCRIPT_RUN_NAMED_KIND, ScriptRepo, SettingsRepo,
};
use forge_types::{
    ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, strip_var_decoration,
};
use time::OffsetDateTime;

use crate::script_run_inline::SCRIPT_PANIC_ERROR_TYPE;
use crate::step_messages;
use forge_engine::SchedulingContext;
use forge_engine::{RuntimeScriptGlobals, ScriptCatalog};

const TARGET_VAR_KEY: &str = "target_var";

const SCRIPT: DynamicSelectField<String> =
    DynamicSelectField::new(SCRIPT_NAME_KEY, "Script", SCRIPT_OPTIONS_KEY);

const TARGET_VAR: TextField = TextField {
    key: TARGET_VAR_KEY,
    label: "Output Variable",
    editor: TextEditor::Line {
        placeholder: "script_result",
    },
    default: "",
    required: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SCRIPT, &TARGET_VAR]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String), ConfigProblem> {
    Ok((
        SCRIPT.read(config, args)?,
        strip_var_decoration(&TARGET_VAR.read(config, args)?),
    ))
}

pub(crate) struct ScriptRunNamedRunner {
    registry: Arc<ScriptCatalog>,
    globals: Arc<dyn ScriptGlobals>,
    publisher: Arc<dyn EventPublisher>,
    settings: Arc<dyn SettingsRepo>,
    scripts: Arc<dyn ScriptRepo>,
}

impl ScriptRunNamedRunner {
    pub(crate) fn new(
        registry: Arc<ScriptCatalog>,
        globals: Arc<dyn GlobalsRepo>,
        publisher: Arc<dyn EventPublisher>,
        settings: Arc<dyn SettingsRepo>,
        scripts: Arc<dyn ScriptRepo>,
    ) -> Self {
        Self {
            registry,
            globals: Arc::new(RuntimeScriptGlobals::new(globals, Arc::clone(&publisher))),
            publisher,
            settings,
            scripts,
        }
    }
}

impl StepCatalogEntry for ScriptRunNamedRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Scripts
    }
    fn label(&self) -> &str {
        "Run Script (Named)"
    }
    fn summary(&self) -> &str {
        "Execute a saved script by name"
    }
    fn search_text(&self) -> &str {
        "run script named execute rhai"
    }
    fn icon_name(&self) -> &str {
        "script"
    }

    fn card_detail(&self, config: &SubActionConfig) -> Option<StepCardDetail> {
        let script_name = card_text(config, SCRIPT_NAME_KEY).unwrap_or("");
        let target = card_text(config, TARGET_VAR_KEY).unwrap_or("");
        Some(StepCardDetail::Text(if target.is_empty() {
            script_name.to_owned()
        } else {
            format!("{script_name} \u{2192} {}", card_variable(target))
        }))
    }
}

#[async_trait]
impl SubActionRunner for ScriptRunNamedRunner {
    fn id(&self) -> &str {
        SCRIPT_RUN_NAMED_KIND
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: TARGET_VAR_KEY.to_owned(),
                kind: None,
                label: "Script result".to_owned(),
            }],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let (name, target_var) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => {
                return (
                    StepTimer::start(ctx, self.id()).invalid_config(&problem),
                    None,
                );
            }
        };
        let started_at = OffsetDateTime::now_utc();
        let wall_start = Instant::now();

        let lookup = self.registry.current(&name, self.scripts.as_ref()).await;
        let compiled = match lookup {
            Ok(Some(compiled)) => compiled,
            unavailable => {
                let failure = match unavailable {
                    Err(e) => forge_engine::storage_failed(e),
                    _ => step_messages::script_not_found(name.as_str()),
                };
                let duration_ms =
                    u64::try_from(wall_start.elapsed().as_millis()).unwrap_or(u64::MAX);
                return (
                    SubActionTelemetry {
                        args_in: ::std::collections::BTreeMap::new(),
                        produced: ::std::collections::BTreeMap::new(),
                        kind: SCRIPT_RUN_NAMED_KIND.to_owned(),
                        started_at,
                        duration_ms,
                        outcome: SubActionOutcome::Failed(failure.into()),
                        position: forge_types::StepPosition::TopLevel(ctx.index),
                    },
                    None,
                );
            }
        };

        let script_id = compiled.record.id;
        let body = compiled.record.body.clone();
        let contract = compiled.record.contract.clone();
        let arg_stack_clone = ctx.arg_stack.clone();
        let parent_event_id = ctx.parent_event_id;
        let session = ScriptSession::open(
            self.settings.as_ref(),
            Arc::clone(&self.publisher),
            Arc::clone(&self.globals),
            parent_event_id,
            ScriptCapabilities {
                speak: self.registry.speak_requester(),
                integrations: ctx.executor.integration_availability(),
                latest_values: self.registry.latest_values(),
                scheduler: self
                    .registry
                    .action_scheduler(SchedulingContext::of_run(ctx)),
            },
        )
        .await;

        let exec_event = ScriptStarted {
            script_id: Some(script_id),
            script_name: Some(name.as_str().to_owned()),
            is_inline: false,
        }
        .into_event(EventSource::Rhai, Some(parent_event_id));
        let script_event_id = exec_event.id;
        self.publisher.publish(exec_event);

        let exec_result = session.run_for_value(body, contract, arg_stack_clone).await;

        let duration_ms = u64::try_from(wall_start.elapsed().as_millis()).unwrap_or(u64::MAX);

        let (outcome, updated_stack) = match exec_result {
            Ok(Ok(value)) => match value {
                Some(value) if !target_var.is_empty() => {
                    let stack = ctx.arg_stack.clone().set(target_var.clone(), value);
                    (SubActionOutcome::Success, Some(stack))
                }
                _ => (SubActionOutcome::Success, None),
            },
            Ok(Err(script_err)) => {
                let message = format!("script '{name}' failed: {script_err}");
                ScriptFailed {
                    script_id: Some(script_id),
                    script_name: Some(name.as_str().to_owned()),
                    is_inline: false,
                    error_type: script_err.error_type().to_owned(),
                    message: message.clone(),
                }
                .publish(
                    self.publisher.as_ref(),
                    EventSource::Rhai,
                    Some(script_event_id),
                );
                (
                    SubActionOutcome::Failed(
                        step_messages::script_failed(name.as_str(), &script_err).into(),
                    ),
                    None,
                )
            }
            Err(join_err) => {
                ScriptFailed {
                    script_id: Some(script_id),
                    script_name: Some(name.as_str().to_owned()),
                    is_inline: false,
                    error_type: SCRIPT_PANIC_ERROR_TYPE.to_owned(),
                    message: format!("script task panicked: {join_err}"),
                }
                .publish(
                    self.publisher.as_ref(),
                    EventSource::Rhai,
                    Some(script_event_id),
                );
                (
                    SubActionOutcome::Failed(step_messages::script_panicked(join_err).into()),
                    None,
                )
            }
        };

        if ctx.rehearsal().is_none() {
            let status = if matches!(outcome, SubActionOutcome::Success) {
                ExecutionStatus::Success
            } else {
                ExecutionStatus::Error
            };
            if let Err(e) = self
                .scripts
                .record_execution(script_id, started_at, duration_ms, status)
                .await
            {
                tracing::warn!(error = %e, "script_repo.record_execution failed");
            }
        }

        (
            SubActionTelemetry {
                args_in: ::std::collections::BTreeMap::new(),
                produced: ::std::collections::BTreeMap::new(),
                kind: SCRIPT_RUN_NAMED_KIND.to_owned(),
                started_at,
                duration_ms,
                outcome,
                position: forge_types::StepPosition::TopLevel(ctx.index),
            },
            updated_stack,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Sandboxed, sandboxed_backend};
    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_events::Event;
    use forge_events::test_support::NullPublisher;
    use forge_storage::DataProvider;
    use forge_storage::ScriptRecord;
    use forge_storage_sqlite::SqliteBackend;
    use forge_test_support::detail_of;
    use forge_test_support::{failure_message, verbatim_arg};
    use forge_types::Variant;
    use forge_types::{EventId, ScriptContract, ScriptId};
    use rstest::rstest;
    use time::OffsetDateTime;

    const SECRET: &str = "sk-live-0123456789";

    struct NamedRun {
        outcome: SubActionOutcome,
        stack: Option<ArgStack>,
        exec: Option<Event>,
        error: Option<Event>,
        script_id: ScriptId,
    }

    async fn run_named(body: &str) -> NamedRun {
        run_named_into(body, "").await
    }

    async fn run_named_into(body: &str, target_var: &str) -> NamedRun {
        let backend = sandboxed_backend().await.map(Arc::new);
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let publisher: Arc<dyn EventPublisher> = Arc::clone(&bus) as Arc<dyn EventPublisher>;

        let script_id = ScriptId::new();
        let ts = OffsetDateTime::now_utc();
        let record = ScriptRecord {
            id: script_id,
            name: "greet".to_owned(),
            body: body.to_owned(),
            contract: ScriptContract::default(),
            enabled: true,
            created_at: ts,
            last_modified: ts,
        };
        backend.script_repo().save(record).await.unwrap();

        let runner = ScriptRunNamedRunner::new(
            Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default())),
            backend.globals_repo(),
            publisher,
            backend.settings_repo(),
            backend.script_repo(),
        );

        let mut config = runner.default_config();
        config.insert(
            "script_name".to_owned(),
            Variant::String("greet".to_owned()),
        );
        config.insert(
            TARGET_VAR_KEY.to_owned(),
            Variant::String(target_var.to_owned()),
        );

        let mut sub = bus.subscribe();
        let arg_stack = ArgStack::default();
        let dummy_pub: Arc<dyn EventPublisher> = Arc::clone(&bus) as Arc<dyn EventPublisher>;
        let ctx =
            forge_registry::RunContext::leaf(&arg_stack, 0, EventId::new(), dummy_pub.as_ref());

        let (telemetry, stack) = runner.execute(&config, &ctx).await;

        let mut exec = None;
        let mut error = None;
        while let Ok(Some(ev)) = sub.try_recv() {
            match ev.kind.as_str() {
                "script.exec" => exec = Some(ev),
                "script.error" => error = Some(ev),
                _ => {}
            }
        }
        NamedRun {
            outcome: telemetry.outcome,
            stack,
            exec,
            error,
            script_id,
        }
    }

    mod events {
        use super::*;

        async fn failing_run_event(kind: &str) -> (Event, ScriptId) {
            let NamedRun {
                exec,
                error,
                script_id,
                ..
            } = run_named("throw \"boom\";").await;
            let event = match kind {
                "exec" => exec.expect("named run must emit script.exec"),
                _ => error.expect("failing named run must emit script.error"),
            };
            (event, script_id)
        }

        #[rstest]
        #[case::exec("exec")]
        #[case::error("error")]
        #[tokio::test]
        async fn carry_resolved_script_identity(#[case] kind: &str) {
            let (event, script_id) = failing_run_event(kind).await;
            assert_eq!(
                (
                    event.payload["script_id"].as_str(),
                    event.payload["script_name"].as_str()
                ),
                (Some(script_id.to_string().as_str()), Some("greet"))
            );
        }

        #[rstest]
        #[case::exec("exec")]
        #[case::error("error")]
        #[tokio::test]
        async fn clear_inline_flag(#[case] kind: &str) {
            let (event, _) = failing_run_event(kind).await;
            assert_eq!(event.payload["is_inline"].as_bool(), Some(false));
        }
    }

    mod failure {
        use super::*;

        async fn failing_run() -> NamedRun {
            run_named(&format!("let token = \"{SECRET}\"; let x = 1 / 0;")).await
        }

        #[tokio::test]
        async fn step_message_names_script_with_runtime_detail() {
            let NamedRun { outcome, .. } = failing_run().await;
            let message = failure_message(&outcome);
            assert_eq!(
                (message.code(), verbatim_arg(message, "name")),
                (&step_messages::SCRIPT_FAILED, Some("greet"))
            );
            assert!(detail_of(message).is_some_and(|d| d.starts_with("runtime error:")));
        }

        #[tokio::test]
        async fn step_message_omits_script_body() {
            let NamedRun { outcome, .. } = failing_run().await;
            let message = failure_message(&outcome);
            assert!(
                !serde_json::to_string(message).unwrap().contains(SECRET),
                "{message:?}"
            );
        }

        #[tokio::test]
        async fn error_event_omits_script_body() {
            let NamedRun { error, .. } = failing_run().await;
            let payload = error
                .expect("failing named run must emit script.error")
                .payload;
            assert!(!payload.to_string().contains(SECRET), "{payload}");
        }
    }

    mod return_value {
        use super::*;

        #[tokio::test]
        async fn map_is_stored_in_target_variable() {
            let NamedRun { stack, .. } =
                run_named_into(r#"#{name: "ana", tags: [1, 2]}"#, "result").await;

            assert_eq!(
                stack.and_then(|s| s.get("result").cloned()),
                Some(Variant::Object(std::collections::BTreeMap::from([
                    ("name".to_owned(), Variant::String("ana".to_owned())),
                    (
                        "tags".to_owned(),
                        Variant::Array(vec![Variant::Int(1), Variant::Int(2)])
                    ),
                ])))
            );
        }

        #[tokio::test]
        async fn nothing_succeeds_without_touching_variables() {
            let NamedRun { outcome, stack, .. } = run_named_into("let x = 1;", "result").await;

            assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
            assert!(stack.is_none());
        }

        #[tokio::test]
        async fn unstorable_value_fails_step_naming_script() {
            let NamedRun { outcome, stack, .. } = run_named_into("[1, ()]", "result").await;

            let message = failure_message(&outcome);
            assert_eq!(
                (message.code(), verbatim_arg(message, "name")),
                (&step_messages::SCRIPT_FAILED, Some("greet"))
            );
            assert!(stack.is_none());
        }
    }

    struct NamedScript {
        backend: Sandboxed<Arc<SqliteBackend>>,
        registry: Arc<ScriptCatalog>,
        runner: ScriptRunNamedRunner,
        config: SubActionConfig,
        record: ScriptRecord,
    }

    impl NamedScript {
        async fn saved(body: &str) -> Self {
            let backend = sandboxed_backend().await.map(Arc::new);
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let registry = Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default()));
            let runner = ScriptRunNamedRunner::new(
                Arc::clone(&registry),
                backend.globals_repo(),
                Arc::clone(&bus) as Arc<dyn EventPublisher>,
                backend.settings_repo(),
                backend.script_repo(),
            );
            let mut config = runner.default_config();
            config.insert(
                "script_name".to_owned(),
                Variant::String("greet".to_owned()),
            );
            config.insert(TARGET_VAR_KEY.to_owned(), Variant::String("out".to_owned()));
            let now = OffsetDateTime::now_utc();
            let record = ScriptRecord {
                id: ScriptId::new(),
                name: "greet".to_owned(),
                body: body.to_owned(),
                contract: ScriptContract::default(),
                enabled: true,
                created_at: now,
                last_modified: now,
            };
            backend.script_repo().save(record.clone()).await.unwrap();
            Self {
                backend,
                registry,
                runner,
                config,
                record,
            }
        }

        async fn run(&self) -> (SubActionOutcome, Option<ArgStack>) {
            let stack = ArgStack::default();
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
            let (telemetry, produced) = self.runner.execute(&self.config, &ctx).await;
            (telemetry.outcome, produced)
        }

        async fn output(&self) -> Option<Variant> {
            let (outcome, produced) = self.run().await;
            assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
            produced.and_then(|stack| stack.get("out").cloned())
        }

        async fn stored_with(&self, change: impl FnOnce(&mut ScriptRecord)) {
            let mut record = self.record.clone();
            change(&mut record);
            self.backend.script_repo().save(record).await.unwrap();
        }

        async fn assert_gone(&self) {
            let (outcome, produced) = self.run().await;
            assert_eq!(
                failure_message(&outcome).code(),
                &step_messages::SCRIPT_NOT_FOUND
            );
            assert!(produced.is_none());
            assert!(self.registry.get_by_name("greet").await.is_none());
        }
    }

    struct RunOf(Option<forge_types::RehearsalKind>);

    #[async_trait]
    impl forge_registry::ChainExecutor for RunOf {
        async fn run_child_chain(
            &self,
            _: &[forge_types::SubActionStep],
            _: &ArgStack,
            _: EventId,
        ) -> Result<forge_registry::ChildChainOutcome, forge_registry::RegistryError> {
            Err(forge_registry::RegistryError::DepthExceeded(0))
        }

        fn cancel_signal(&self) -> forge_registry::CancelSignal {
            forge_registry::CancelSignal::new()
        }

        fn running_action(&self) -> Option<forge_registry::RunningAction> {
            Some(forge_registry::RunningAction {
                action_id: forge_types::ActionId::new(),
                start_event_id: EventId::new(),
                trigger_event_id: EventId::new(),
                rehearsal: self.0,
            })
        }
    }

    impl NamedScript {
        async fn recorded_after_one_run_of(
            &self,
            rehearsal: Option<forge_types::RehearsalKind>,
        ) -> bool {
            let stack = ArgStack::default();
            let executor = RunOf(rehearsal);
            let ctx = RunContext {
                executor: &executor,
                ..RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher)
            };
            let (telemetry, _) = self.runner.execute(&self.config, &ctx).await;
            assert!(
                matches!(telemetry.outcome, SubActionOutcome::Success),
                "{:?}",
                telemetry.outcome
            );
            self.backend
                .script_repo()
                .telemetry(self.record.id)
                .await
                .unwrap()
                .last_run
                .is_some()
        }
    }

    #[rstest]
    #[case::live(None, true)]
    #[case::test_run(Some(forge_types::RehearsalKind::TestRun), false)]
    #[case::replay(Some(forge_types::RehearsalKind::Replay), false)]
    #[tokio::test]
    async fn run_stats_count_only_live_runs(
        #[case] rehearsal: Option<forge_types::RehearsalKind>,
        #[case] recorded: bool,
    ) {
        let script = NamedScript::saved("1").await;

        assert_eq!(script.recorded_after_one_run_of(rehearsal).await, recorded);
    }

    mod name_lookup {
        use super::*;

        enum Removal {
            Disabled,
            Deleted,
            Archived,
            Uncompilable,
        }

        #[tokio::test]
        async fn script_saved_after_boot_runs_without_reload() {
            let script = NamedScript::saved("41 + 1").await;

            assert_eq!(script.output().await, Some(Variant::Int(42)));
        }

        #[tokio::test]
        async fn edit_saved_after_first_run_is_what_runs_next() {
            let script = NamedScript::saved("1").await;
            script.output().await;

            script
                .stored_with(|record| record.body = "2".to_owned())
                .await;

            assert_eq!(script.output().await, Some(Variant::Int(2)));
        }

        #[rstest]
        #[case::disabled(Removal::Disabled)]
        #[case::deleted(Removal::Deleted)]
        #[case::archived(Removal::Archived)]
        #[case::uncompilable(Removal::Uncompilable)]
        #[tokio::test]
        async fn stops_resolving_after_script_leaves_reach(#[case] removal: Removal) {
            let script = NamedScript::saved("1").await;
            script.output().await;

            match removal {
                Removal::Disabled => script.stored_with(|record| record.enabled = false).await,
                Removal::Deleted => script
                    .backend
                    .commit_changes(&[forge_storage::StoreChange::DeleteScript(script.record.id)])
                    .await
                    .unwrap(),
                Removal::Archived => {
                    script
                        .backend
                        .script_repo()
                        .archive_script(script.record.id)
                        .await
                        .unwrap();
                }
                Removal::Uncompilable => {
                    script
                        .stored_with(|record| record.body = "let = ;".to_owned())
                        .await
                }
            }

            script.assert_gone().await;
        }
    }

    #[tokio::test]
    async fn unreadable_storage_fails_as_storage_error_not_missing_script() {
        let mut repo = forge_storage::MockScriptRepo::new();
        repo.expect_get_by_name().returning(|_| {
            Err(forge_storage::StorageError::Connection {
                reason: "disk gone".to_owned(),
            })
        });
        let backend = sandboxed_backend().await.map(Arc::new);
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let runner = ScriptRunNamedRunner::new(
            Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default())),
            backend.globals_repo(),
            bus,
            backend.settings_repo(),
            Arc::new(repo),
        );
        let mut config = runner.default_config();
        config.insert(
            "script_name".to_owned(),
            Variant::String("greet".to_owned()),
        );
        let stack = ArgStack::default();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

        let (telemetry, _) = runner.execute(&config, &ctx).await;

        assert_eq!(
            failure_message(&telemetry.outcome).code(),
            forge_engine::storage_failed("").code()
        );
    }
}
