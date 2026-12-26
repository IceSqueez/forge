use forge_registry::GLOBAL_SET_KIND_ID;
use forge_registry::{StepCardDetail, card_text};
use std::sync::Arc;

use async_trait::async_trait;
use forge_events::EventSource;
use forge_registry::GLOBAL_OPTIONS_KEY;
use forge_registry::{
    ConfigProblem, ConfigSpec, PickedTextField, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TextEditor, TextField, TextPicker, ToggleField, TypedField,
};
use forge_storage::GlobalsRepo;
use forge_types::{
    ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, strip_var_decoration,
};

use crate::core_globals_shared::NAME_KEY;
use crate::global_mutation::GlobalMutation;

pub const GLOBAL_VALUE_KEY: &str = "value";

const NAME: PickedTextField = PickedTextField {
    key: NAME_KEY,
    label: "Variable Name",
    picker: TextPicker::Options {
        options_key: GLOBAL_OPTIONS_KEY,
    },
    default: "",
    required: true,
};

const VALUE: TextField = TextField {
    key: GLOBAL_VALUE_KEY,
    label: "Value",
    editor: TextEditor::Line { placeholder: "42" },
    default: "",
    required: false,
};

const PERSISTED: ToggleField = ToggleField {
    key: "persisted",
    label: "Persist across restarts",
    default: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&NAME, &VALUE, &PERSISTED]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String, bool), ConfigProblem> {
    Ok((
        strip_var_decoration(&NAME.read(config, args)?),
        VALUE.read(config, args)?,
        PERSISTED.read(config, args)?,
    ))
}

pub(crate) struct CoreGlobalsSetRunner {
    globals: Arc<dyn GlobalsRepo>,
}

impl CoreGlobalsSetRunner {
    pub(crate) fn new(globals: Arc<dyn GlobalsRepo>) -> Self {
        Self { globals }
    }
}

impl StepCatalogEntry for CoreGlobalsSetRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Globals
    }
    fn label(&self) -> &str {
        "Set Global"
    }
    fn summary(&self) -> &str {
        "Set a global variable to a value"
    }
    fn search_text(&self) -> &str {
        "set global variable store write"
    }
    fn icon_name(&self) -> &str {
        "database"
    }

    fn card_detail(&self, config: &SubActionConfig) -> Option<StepCardDetail> {
        let name = card_text(config, crate::core_globals_shared::NAME_KEY).unwrap_or("");
        let value = card_text(config, GLOBAL_VALUE_KEY).unwrap_or("");
        Some(StepCardDetail::Text(format!("{name} = \"{value}\"")))
    }
}

#[async_trait]
impl SubActionRunner for CoreGlobalsSetRunner {
    fn id(&self) -> &str {
        GLOBAL_SET_KIND_ID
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
        let (name, raw, persisted) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let variant = crate::variant_text::parse_variant(&raw);

        let mutation = GlobalMutation {
            globals: self.globals.as_ref(),
            publisher: ctx.publisher,
            source: EventSource::Core,
            caused_by: ctx.parent_event_id,
        };
        let outcome = match mutation.set(&name, variant, persisted).await {
            Ok(_previous) => SubActionOutcome::Success,
            Err(e) => SubActionOutcome::Failed(forge_engine::storage_failed(e).into()),
        };

        (timer.finish(outcome), None)
    }
}
