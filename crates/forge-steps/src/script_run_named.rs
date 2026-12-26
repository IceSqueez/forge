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

use crate::global_mutation::RuntimeScriptGlobals;
use crate::script_catalog::{SCRIPT_PANIC_ERROR_TYPE, ScriptCatalog};
use crate::step_messages;
use forge_engine::SchedulingContext;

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
