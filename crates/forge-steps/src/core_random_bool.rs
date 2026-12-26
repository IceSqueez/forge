use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, NumberField, ProducedVariable, RunContext, StepCatalogEntry,
    StepTimer, StoredNumber, SubActionCategory, SubActionIo, SubActionRunner, TypedField,
    ValueBounds, VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};

const PROBABILITY_KEY: &str = "probability_true";
const INTO_VAR_KEY: &str = "into_var";

const PROBABILITY: NumberField = NumberField {
    key: PROBABILITY_KEY,
    label: "Probability of True (0..1)",
    placeholder: "0.5",
    default: StoredNumber::Text("0.5"),
    bounds: ValueBounds {
        min: Some(0),
        max: Some(1),
    },
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: "random_result",
    default: "",
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&PROBABILITY, &INTO_VAR]);

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<(f64, String), ConfigProblem> {
    Ok((
        PROBABILITY.read(config, args)?,
        INTO_VAR.read(config, args)?,
    ))
}

pub(crate) struct CoreRandomBoolRunner;

impl StepCatalogEntry for CoreRandomBoolRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        "Random Bool (Weighted)"
    }
    fn summary(&self) -> &str {
        "Generate a weighted random boolean and store it in a variable"
    }
    fn search_text(&self) -> &str {
        "random bool boolean weighted probability chance true false"
    }
    fn icon_name(&self) -> &str {
        "dice"
    }
}

#[async_trait]
impl SubActionRunner for CoreRandomBoolRunner {
    fn id(&self) -> &str {
        "core.random.bool"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::Bool),
                label: "Random boolean".to_owned(),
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
        let (probability, into_var) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let value = rand::random_bool(probability);
        let new_stack = ctx.arg_stack.clone().set(into_var, Variant::Bool(value));

        (timer.success(), Some(new_stack))
    }
}
