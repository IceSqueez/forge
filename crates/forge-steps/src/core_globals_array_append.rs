use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{EventSource, GlobalArrayAppended, TypedEvent};
use forge_registry::{
    ConfigProblem, ConfigSpec, IntegerEditor, IntegerField, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionRunner, TextEditor, TextField, TypedField, ValueBounds,
};
use forge_storage::{GlobalsRepo, StorageError};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::core_globals_shared::{GLOBAL_BY_NAME, global_name};
use crate::step_messages;

const UNBOUNDED_LENGTH: i64 = 0;

const VALUE: TextField = TextField {
    key: "value",
    label: "Value to Append",
    editor: TextEditor::Line {
        placeholder: "item",
    },
    default: "",
    required: false,
};

const MAX_LENGTH: IntegerField = IntegerField {
    key: "max_length",
    label: "Max Length (0 = unbounded)",
    editor: IntegerEditor::Number,
    default: UNBOUNDED_LENGTH,
    bounds: ValueBounds {
        min: Some(UNBOUNDED_LENGTH),
        max: None,
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&GLOBAL_BY_NAME, &VALUE, &MAX_LENGTH]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String, i64), ConfigProblem> {
    Ok((
        global_name(&GLOBAL_BY_NAME, config, args)?,
        VALUE.read(config, args)?,
        MAX_LENGTH.read(config, args)?,
    ))
}

pub(crate) struct CoreGlobalsArrayAppendRunner {
    globals: Arc<dyn GlobalsRepo>,
}

impl CoreGlobalsArrayAppendRunner {
    pub(crate) fn new(globals: Arc<dyn GlobalsRepo>) -> Self {
        Self { globals }
    }
}

impl StepCatalogEntry for CoreGlobalsArrayAppendRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Globals
    }
    fn label(&self) -> &str {
        "Append to Global Array"
    }
    fn summary(&self) -> &str {
        "Append a value to a global array variable"
    }
    fn search_text(&self) -> &str {
        "append push array global list add item"
    }
    fn icon_name(&self) -> &str {
        "list-plus"
    }
}

#[async_trait]
impl SubActionRunner for CoreGlobalsArrayAppendRunner {
    fn id(&self) -> &str {
        "core.globals.array_append"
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
        let (resolved_key, raw_value, max_len) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let item = crate::variant_text::parse_variant(&raw_value);
        let element_json = item.to_plain_json();
        let bound =
            (max_len > UNBOUNDED_LENGTH).then(|| usize::try_from(max_len).unwrap_or(usize::MAX));

        let outcome = match self.globals.array_append(&resolved_key, item, bound).await {
            Ok(new_len) => {
                GlobalArrayAppended {
                    key: resolved_key.clone(),
                    new_length: new_len,
                    element: element_json,
                }
                .publish(
                    ctx.publisher,
                    EventSource::Core,
                    Some(ctx.parent_event_id),
                );
                SubActionOutcome::Success
            }
            Err(StorageError::TypeMismatch { actual, .. }) => {
                SubActionOutcome::Failed(step_messages::global_not_array(&actual).into())
            }
            Err(e) => SubActionOutcome::Failed(forge_engine::storage_failed(e).into()),
        };

        (timer.finish(outcome), None)
    }
}
