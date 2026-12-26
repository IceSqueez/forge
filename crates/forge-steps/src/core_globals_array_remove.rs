use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{EventSource, GlobalArrayRemoved, TypedEvent};
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TextField, ToggleField, TypedField,
};
use forge_storage::{GlobalsRepo, StorageError};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::core_globals_shared::{GLOBAL_BY_NAME, global_name};
use crate::step_messages;

const VALUE: TextField = TextField {
    key: "value",
    label: "Value to Remove",
    editor: TextEditor::Line {
        placeholder: "item",
    },
    default: "",
    required: false,
};

const REMOVE_ALL: ToggleField = ToggleField {
    key: "remove_all",
    label: "Remove All Matches",
    default: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&GLOBAL_BY_NAME, &VALUE, &REMOVE_ALL]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String, bool), ConfigProblem> {
    Ok((
        global_name(&GLOBAL_BY_NAME, config, args)?,
        VALUE.read(config, args)?,
        REMOVE_ALL.read(config, args)?,
    ))
}

pub(crate) struct CoreGlobalsArrayRemoveRunner {
    globals: Arc<dyn GlobalsRepo>,
}

impl CoreGlobalsArrayRemoveRunner {
    pub(crate) fn new(globals: Arc<dyn GlobalsRepo>) -> Self {
        Self { globals }
    }
}

impl StepCatalogEntry for CoreGlobalsArrayRemoveRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Globals
    }
    fn label(&self) -> &str {
        "Remove from Global Array"
    }
    fn summary(&self) -> &str {
        "Remove matching items from a global array variable"
    }
    fn search_text(&self) -> &str {
        "remove delete array global list item filter"
    }
    fn icon_name(&self) -> &str {
        "list-minus"
    }
}

#[async_trait]
impl SubActionRunner for CoreGlobalsArrayRemoveRunner {
    fn id(&self) -> &str {
        "core.globals.array_remove"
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
        let (resolved_key, raw_value, remove_all) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let target = crate::variant_text::parse_variant(&raw_value);

        let outcome = match self
            .globals
            .array_remove(&resolved_key, &target, remove_all)
            .await
        {
            Ok(new_len) => {
                GlobalArrayRemoved {
                    key: resolved_key.clone(),
                    new_length: new_len,
                    element: target.to_plain_json(),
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
                SubActionOutcome::Failed(step_messages::global_not_array(&actual).into())
            }
            Err(e) => SubActionOutcome::Failed(forge_engine::storage_failed(e).into()),
        };

        (timer.finish(outcome), None)
    }
}
