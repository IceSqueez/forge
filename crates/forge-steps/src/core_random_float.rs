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

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::test_support::NullPublisher;
    use rstest::rstest;

    use forge_types::EventId;
    use forge_types::SubActionOutcome;

    fn cfg_v(min: Variant, max: Variant, into: &str) -> SubActionConfig {
        let mut c = SubActionConfig::new();
        c.insert("min".to_owned(), min);
        c.insert("max".to_owned(), max);
        c.insert("into_var".to_owned(), Variant::String(into.to_owned()));
        c
    }

    fn cfg(min: f64, max: f64, into: &str) -> SubActionConfig {
        cfg_v(Variant::Float(min), Variant::Float(max), into)
    }

    async fn run(cfg: &SubActionConfig) -> (SubActionOutcome, Option<ArgStack>) {
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        let (telemetry, produced) = CoreRandomFloatRunner.execute(cfg, &ctx).await;
        (telemetry.outcome, produced)
    }

    fn sampled(produced: Option<ArgStack>) -> f64 {
        match produced.unwrap().get("r") {
            Some(Variant::Float(f)) => *f,
            other => panic!("expected Float in scope, got {other:?}"),
        }
    }

    mod sample {
        use super::*;

        #[tokio::test]
        async fn always_lands_within_inclusive_bounds() {
            let cfg = cfg(2.0, 5.0, "r");
            for _ in 0..200 {
                let f = sampled(run(&cfg).await.1);
                assert!((2.0..=5.0).contains(&f), "out of bounds: {f}");
            }
        }

        #[tokio::test]
        async fn span_of_exactly_f64_max_lands_within_bounds() {
            let half = f64::MAX / 2.0;
            let f = sampled(run(&cfg(-half, half, "r")).await.1);
            assert!((-half..=half).contains(&f), "out of bounds: {f}");
        }

        #[tokio::test]
        async fn equal_bounds_yield_that_exact_value() {
            let (_outcome, produced) = run(&cfg(3.5, 3.5, "r")).await;
            assert_eq!(produced.unwrap().get("r"), Some(&Variant::Float(3.5)));
        }
    }

    mod failure {
        use super::*;

        #[rstest]
        #[case::nan_min("min", cfg(f64::NAN, 1.0, "r"))]
        #[case::infinite_max(
            "max",
            cfg_v(Variant::Float(0.0), Variant::String("inf".to_owned()), "r")
        )]
        #[tokio::test]
        async fn non_finite_bound_names_bound(#[case] key: &str, #[case] cfg: SubActionConfig) {
            let (outcome, _) = run(&cfg).await;
            assert!(
                matches!(&outcome, SubActionOutcome::Failed(m) if forge_test_support::is_field_problem(m, key, "config.not_a_number")),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::min_above_max(cfg(5.0, 1.0, "r"))]
        #[case::unparseable_min(cfg_v(
            Variant::String("abc".to_owned()),
            Variant::Float(1.0),
            "r"
        ))]
        #[case::span_overflowing_f64(cfg(-1e308, 1e308, "r"))]
        #[case::nan_min(cfg(f64::NAN, 1.0, "r"))]
        #[tokio::test]
        async fn produces_no_variables(#[case] cfg: SubActionConfig) {
            let (outcome, produced) = run(&cfg).await;
            assert!(matches!(outcome, SubActionOutcome::Failed(_)));
            assert!(produced.is_none());
        }
    }
}
