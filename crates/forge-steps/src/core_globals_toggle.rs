use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{EventSource, GlobalToggled, TypedEvent};
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
};
use forge_storage::{GlobalsRepo, StorageError};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::core_globals_shared::{GLOBAL_BY_NAME, global_name};
use crate::step_messages;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&GLOBAL_BY_NAME]);

pub(crate) struct CoreGlobalsToggleRunner {
    globals: Arc<dyn GlobalsRepo>,
}

impl CoreGlobalsToggleRunner {
    pub(crate) fn new(globals: Arc<dyn GlobalsRepo>) -> Self {
        Self { globals }
    }
}

impl StepCatalogEntry for CoreGlobalsToggleRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Globals
    }
    fn label(&self) -> &str {
        "Toggle Global"
    }
    fn summary(&self) -> &str {
        "Flip a boolean global variable between true and false"
    }
    fn search_text(&self) -> &str {
        "toggle global variable bool boolean flip switch"
    }
    fn icon_name(&self) -> &str {
        "toggle"
    }
}

#[async_trait]
impl SubActionRunner for CoreGlobalsToggleRunner {
    fn id(&self) -> &str {
        "core.globals.toggle"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let resolved_key = match global_name(&GLOBAL_BY_NAME, config, ctx.arg_stack) {
            Ok(key) => key,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let outcome = match self.globals.toggle(&resolved_key).await {
            Ok(flipped) => {
                GlobalToggled {
                    key: resolved_key.clone(),
                    new_value: flipped,
                    prev_value: !flipped,
                }
                .publish(
                    ctx.publisher,
                    EventSource::Core,
                    Some(ctx.parent_event_id),
                );
                SubActionOutcome::Success
            }
            Err(StorageError::NotFound { .. }) => {
                SubActionOutcome::Failed(step_messages::global_missing(&resolved_key).into())
            }
            Err(StorageError::TypeMismatch { actual, .. }) => {
                SubActionOutcome::Failed(step_messages::global_not_bool(&actual).into())
            }
            Err(e) => SubActionOutcome::Failed(forge_engine::storage_failed(e).into()),
        };

        (timer.finish(outcome), None)
    }
}
