use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, ProducedVariable, RunContext, StepCatalogEntry, StepExposure,
    StepTimer, SubActionCategory, SubActionIo, SubActionRunner, TextEditor, TextField, TypedField,
    ValueField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, strip_var_decoration};

const NAME_KEY: &str = "name";

const NAME: TextField = TextField {
    key: NAME_KEY,
    label: "Variable Name",
    editor: TextEditor::Line {
        placeholder: "my_var",
    },
    default: "",
    required: true,
};

const VALUE: ValueField = ValueField {
    key: "value",
    label: "Value",
    placeholder: "hello",
    default: "",
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&NAME, &VALUE]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, Variant), ConfigProblem> {
    let name = strip_var_decoration(&NAME.read(config, args)?);
    let value = match VALUE.read(config, args)? {
        Variant::String(text) => crate::variant_text::parse_variant(&text),
        other => other,
    };
    Ok((name, value))
}

pub struct CoreArgsSetRunner;

impl StepCatalogEntry for CoreArgsSetRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "Set Local Arg"
    }
    fn summary(&self) -> &str {
        "Set a variable in the current execution's ArgStack"
    }
    fn search_text(&self) -> &str {
        "set local arg variable execution stack transient"
    }
    fn icon_name(&self) -> &str {
        "variable"
    }
}

#[async_trait]
impl SubActionRunner for CoreArgsSetRunner {
    fn id(&self) -> &str {
        "core.args.set"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: NAME_KEY.to_owned(),
                kind: None,
                label: "Argument value".to_owned(),
            }],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (name, value) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let new_stack = ctx.arg_stack.clone().set(name, value);
        (timer.success(), Some(new_stack))
    }
}
