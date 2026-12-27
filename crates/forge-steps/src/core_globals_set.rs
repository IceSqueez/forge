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
use forge_engine::GlobalMutation;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::MapGlobals;
    use crate::variant_text::parse_variant;
    use forge_events::test_support::NullPublisher;
    use rstest::rstest;

    use forge_registry::RunContext;
    use forge_types::Variant;
    use forge_types::{ArgStack, EventId};

    #[rstest]
    #[case::int("42", Variant::Int(42))]
    #[case::negative_int("-7", Variant::Int(-7))]
    #[case::float("3.99", Variant::Float(3.99))]
    #[case::lowercase_true("true", Variant::Bool(true))]
    #[case::uppercase_true("TRUE", Variant::Bool(true))]
    #[case::lowercase_false("false", Variant::Bool(false))]
    #[case::capitalized_false("False", Variant::Bool(false))]
    #[case::word("hello", Variant::String("hello".to_owned()))]
    #[case::empty("", Variant::String(String::new()))]
    fn parse_variant_infers_type_from_text(#[case] text: &str, #[case] expected: Variant) {
        assert_eq!(parse_variant(text), expected);
    }

    #[rstest]
    #[case::persisted(Some(true), true)]
    #[case::session(Some(false), false)]
    #[case::absent_defaults_to_session(None, false)]
    #[tokio::test]
    async fn stores_configured_persisted_flag(
        #[case] configured: Option<bool>,
        #[case] expected: bool,
    ) {
        let globals = Arc::new(MapGlobals::default());
        let mut config = SubActionConfig::new();
        config.insert("name".to_owned(), Variant::String("counter".to_owned()));
        config.insert("value".to_owned(), Variant::String("42".to_owned()));
        if let Some(p) = configured {
            config.insert("persisted".to_owned(), Variant::Bool(p));
        }
        let runner = CoreGlobalsSetRunner::new(Arc::clone(&globals) as Arc<dyn GlobalsRepo>);
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

        let outcome = runner.execute(&config, &ctx).await.0.outcome;

        assert!(matches!(outcome, SubActionOutcome::Success));
        assert_eq!(globals.persisted_flag("counter"), Some(expected));
    }

    #[rstest]
    #[case::picked_name("counter", "counter")]
    #[case::variable_name("%which%", "stream_counter")]
    #[tokio::test]
    async fn sets_resolved_global_name(#[case] stored: &str, #[case] set: &str) {
        let globals = Arc::new(MapGlobals::default());
        let config = SubActionConfig::from([
            ("name".to_owned(), Variant::String(stored.to_owned())),
            ("value".to_owned(), Variant::String("42".to_owned())),
        ]);
        let runner = CoreGlobalsSetRunner::new(Arc::clone(&globals) as Arc<dyn GlobalsRepo>);
        let stack = ArgStack::new().set(
            "which".to_owned(),
            Variant::String("stream_counter".to_owned()),
        );
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

        runner.execute(&config, &ctx).await;

        assert_eq!(globals.snapshot(set), Some(Variant::Int(42)));
    }
}
