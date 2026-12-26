use crate::step_messages;
use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, Interpolation, NumberField, ProducedVariable,
    RunContext, StepCatalogEntry, StepTimer, StoredNumber, SubActionCategory, SubActionIo,
    SubActionRunner, TypedField, ValueBounds, VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};
use rand::RngExt;

const INTO_VAR_KEY: &str = "into_var";

const MIN: NumberField = NumberField {
    key: "min",
    label: "Minimum",
    placeholder: "0.0",
    default: StoredNumber::Text("0.0"),
    bounds: ValueBounds::UNBOUNDED,
};

const MAX: NumberField = NumberField {
    key: "max",
    label: "Maximum",
    placeholder: "1.0",
    default: StoredNumber::Text("1.0"),
    bounds: ValueBounds::UNBOUNDED,
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: "random_result",
    default: "",
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MIN, &MAX, &INTO_VAR]);

fn sampleable(min: f64, max: f64) -> Result<(), ConfigProblem> {
    if min > max {
        return Err(ConfigProblem::field(
            MAX.key,
            ConfigReason::Coded(step_messages::random_max_below_min()),
        ));
    }
    if (max - min).is_finite() {
        Ok(())
    } else {
        Err(ConfigProblem::field(
            MAX.key,
            ConfigReason::Coded(step_messages::random_range_too_wide()),
        ))
    }
}

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(f64, f64, String), ConfigProblem> {
    let min = MIN.read(config, args)?;
    let max = MAX.read(config, args)?;
    sampleable(min, max)?;
    Ok((min, max, INTO_VAR.read(config, args)?))
}

pub(crate) struct CoreRandomFloatRunner;

impl StepCatalogEntry for CoreRandomFloatRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        "Random Float"
    }
    fn summary(&self) -> &str {
        "Generate a random float in [min, max] and store it in a variable"
    }
    fn search_text(&self) -> &str {
        "random float decimal number generate range"
    }
    fn icon_name(&self) -> &str {
        "dice"
    }
}

#[async_trait]
impl SubActionRunner for CoreRandomFloatRunner {
    fn id(&self) -> &str {
        "core.random.float"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        match (
            MIN.peek(config, interpolation)?,
            MAX.peek(config, interpolation)?,
        ) {
            (Some(min), Some(max)) => sampleable(min, max),
            _ => Ok(()),
        }
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::Float),
                label: "Random float".to_owned(),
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
        let (min, max, into_var) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let value = rand::rng().random_range(min..=max);
        let stack = ctx.arg_stack.clone().set(into_var, Variant::Float(value));

        (timer.success(), Some(stack))
    }
}
