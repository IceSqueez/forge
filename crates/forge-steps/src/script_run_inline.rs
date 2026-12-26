use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use forge_events::{EventPublisher, EventSource, ScriptFailed, ScriptStarted, TypedEvent};
use forge_registry::{
    CodeField, CodeKind, CodeLanguage, ConfigSpec, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TypedField,
};
use forge_script::{ScriptCapabilities, ScriptGlobals, ScriptSession};
use forge_storage::{GlobalsRepo, SettingsRepo};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};
use time::OffsetDateTime;

use crate::global_mutation::RuntimeScriptGlobals;
use crate::script_catalog::{SCRIPT_PANIC_ERROR_TYPE, ScriptCatalog};
use crate::step_messages;
use forge_engine::SchedulingContext;

const INLINE_SCRIPT_KIND_ID: &str = "script.run.inline";

const BODY: CodeField = CodeField {
    key: "body",
    label: "Script Body",
    language: CodeLanguage::Rhai,
    kind: CodeKind::Script,
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&BODY]);

pub struct ScriptRunInlineRunner {
    registry: Arc<ScriptCatalog>,
    globals: Arc<dyn ScriptGlobals>,
    publisher: Arc<dyn EventPublisher>,
    settings: Arc<dyn SettingsRepo>,
}

impl ScriptRunInlineRunner {
    pub fn new(
        registry: Arc<ScriptCatalog>,
        globals: Arc<dyn GlobalsRepo>,
        publisher: Arc<dyn EventPublisher>,
        settings: Arc<dyn SettingsRepo>,
    ) -> Self {
        Self {
            registry,
            globals: Arc::new(RuntimeScriptGlobals::new(globals, Arc::clone(&publisher))),
            publisher,
            settings,
        }
    }
}

impl StepCatalogEntry for ScriptRunInlineRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Scripts
    }
    fn label(&self) -> &str {
        "Run Inline Script"
    }
    fn summary(&self) -> &str {
        "Execute a rhai script snippet embedded directly in the config"
    }
    fn search_text(&self) -> &str {
        "run script inline execute rhai code snippet"
    }
    fn icon_name(&self) -> &str {
        "code"
    }
}

#[async_trait]
impl SubActionRunner for ScriptRunInlineRunner {
    fn id(&self) -> &str {
        INLINE_SCRIPT_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let body = match BODY.read(config, ctx.arg_stack) {
            Ok(body) => body,
            Err(problem) => {
                return (
                    StepTimer::start(ctx, self.id()).invalid_config(&problem),
                    None,
                );
            }
        };
        let started_at = OffsetDateTime::now_utc();
        let wall_start = Instant::now();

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
        let arg_stack_clone = ctx.arg_stack.clone();

        let exec_event = ScriptStarted {
            script_id: None,
            script_name: None,
            is_inline: true,
        }
        .into_event(EventSource::Rhai, Some(parent_event_id));
        let script_event_id = exec_event.id;
        self.publisher.publish(exec_event);

        let exec_result = session.run_discarding_value(body, arg_stack_clone).await;

        let duration_ms = u64::try_from(wall_start.elapsed().as_millis()).unwrap_or(u64::MAX);

        let outcome = match exec_result {
            Ok(Ok(_)) => SubActionOutcome::Success,
            Ok(Err(script_err)) => {
                let message = format!("inline script failed: {script_err}");
                ScriptFailed {
                    script_id: None,
                    script_name: None,
                    is_inline: true,
                    error_type: script_err.error_type().to_owned(),
                    message: message.clone(),
                }
                .publish(
                    self.publisher.as_ref(),
                    EventSource::Rhai,
                    Some(script_event_id),
                );
                SubActionOutcome::Failed(step_messages::inline_script_failed(&script_err).into())
            }
            Err(join_err) => {
                ScriptFailed {
                    script_id: None,
                    script_name: None,
                    is_inline: true,
                    error_type: SCRIPT_PANIC_ERROR_TYPE.to_owned(),
                    message: format!("script task panicked: {join_err}"),
                }
                .publish(
                    self.publisher.as_ref(),
                    EventSource::Rhai,
                    Some(script_event_id),
                );
                SubActionOutcome::Failed(step_messages::script_panicked(join_err).into())
            }
        };

        (
            SubActionTelemetry {
                args_in: ::std::collections::BTreeMap::new(),
                produced: ::std::collections::BTreeMap::new(),
                kind: INLINE_SCRIPT_KIND_ID.to_owned(),
                started_at,
                duration_ms,
                outcome,
                position: forge_types::StepPosition::TopLevel(ctx.index),
            },
            None,
        )
    }
}
