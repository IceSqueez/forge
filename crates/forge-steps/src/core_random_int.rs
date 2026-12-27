use async_trait::async_trait;
use forge_registry::RANDOM_INT_KIND_ID;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, IntegerEditor, IntegerField, Interpolation,
    ProducedVariable, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionIo,
    SubActionRunner, TypedField, ValueBounds, VariableField,
};
use forge_registry::{StepCardDetail, card_scalar, card_text, card_variable};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};
use rand::RngExt;

const RANDOM_INT_MIN_KEY: &str = "min";
const RANDOM_INT_MAX_KEY: &str = "max";
const TARGET_VAR_KEY: &str = "target_var";

const MIN: IntegerField = IntegerField {
    key: RANDOM_INT_MIN_KEY,
    label: "Minimum",
    editor: IntegerEditor::Text { placeholder: "1" },
    default: 1,
    bounds: ValueBounds::UNBOUNDED,
};

const MAX: IntegerField = IntegerField {
    key: RANDOM_INT_MAX_KEY,
    label: "Maximum",
    editor: IntegerEditor::Text { placeholder: "100" },
    default: 100,
    bounds: ValueBounds::UNBOUNDED,
};

const TARGET_VAR: VariableField = VariableField {
    key: TARGET_VAR_KEY,
    label: "Output Variable",
    placeholder: "random_result",
    default: "",
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MIN, &MAX, &TARGET_VAR]);

fn ordered(min: i64, max: i64) -> Result<(), ConfigProblem> {
    if min <= max {
        Ok(())
    } else {
        Err(ConfigProblem::field(
            MAX.key,
            ConfigReason::OutOfRange(ValueBounds::at_least(min)),
        ))
    }
}

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(i64, i64, String), ConfigProblem> {
    let min = MIN.read(config, args)?;
    let max = MAX.read(config, args)?;
    ordered(min, max)?;
    Ok((min, max, TARGET_VAR.read(config, args)?))
}

pub(crate) struct CoreRandomIntRunner;

impl StepCatalogEntry for CoreRandomIntRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        "Random Integer"
    }
    fn summary(&self) -> &str {
        "Generate a random integer in [min, max] and store it in a variable"
    }
    fn search_text(&self) -> &str {
        "random integer number generate range"
    }
    fn icon_name(&self) -> &str {
        "dice"
    }

    fn card_detail(&self, config: &SubActionConfig) -> Option<StepCardDetail> {
        let min = card_scalar(config, RANDOM_INT_MIN_KEY);
        let max = card_scalar(config, RANDOM_INT_MAX_KEY);
        let target = card_text(config, TARGET_VAR_KEY).unwrap_or("");
        Some(StepCardDetail::Text(format!(
            "[{min}..{max}] \u{2192} {}",
            card_variable(target)
        )))
    }
}

#[async_trait]
impl SubActionRunner for CoreRandomIntRunner {
    fn id(&self) -> &str {
        RANDOM_INT_KIND_ID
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
            (Some(min), Some(max)) => ordered(min, max),
            _ => Ok(()),
        }
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: TARGET_VAR_KEY.to_owned(),
                kind: Some(VariantKind::Int),
                label: "Random integer".to_owned(),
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
        let (min, max, target_var) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let value = rand::rng().random_range(min..=max);
        let stack = ctx.arg_stack.clone().set(target_var, Variant::Int(value));

        (timer.success(), Some(stack))
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use rstest::rstest;

    use forge_types::{EventId, SubActionOutcome};

    use super::*;

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn cfg(min: Variant, max: Variant) -> SubActionConfig {
        SubActionConfig::from([
            ("min".to_owned(), min),
            ("max".to_owned(), max),
            (TARGET_VAR_KEY.to_owned(), text("roll")),
        ])
    }

    fn args() -> ArgStack {
        ArgStack::new()
            .set("lo".to_owned(), Variant::Int(4))
            .set("hi".to_owned(), Variant::Int(4))
            .set("low".to_owned(), Variant::Int(2))
    }

    async fn run(cfg: &SubActionConfig) -> (SubActionOutcome, Option<ArgStack>) {
        let stack = args();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        let (telemetry, produced) = CoreRandomIntRunner.execute(cfg, &ctx).await;
        (telemetry.outcome, produced)
    }

    fn max_below(min: i64) -> ConfigProblem {
        ConfigProblem::field("max", ConfigReason::OutOfRange(ValueBounds::at_least(min)))
    }

    mod card {
        use super::*;

        #[rstest]
        #[case::text_bounds(Some(text("1")), Some(text("100")), "[1..100] \u{2192} %roll%")]
        #[case::int_bounds(
            Some(Variant::Int(1)),
            Some(Variant::Int(100)),
            "[1..100] \u{2192} %roll%"
        )]
        #[case::templated_bound(
            Some(text("%low%")),
            Some(text("-5")),
            "[%low%..-5] \u{2192} %roll%"
        )]
        #[case::missing_bounds(None, None, "[..] \u{2192} %roll%")]
        fn shows_bounds_as_stored(
            #[case] min: Option<Variant>,
            #[case] max: Option<Variant>,
            #[case] expected: &str,
        ) {
            let mut config = SubActionConfig::new();
            for (key, bound) in [(RANDOM_INT_MIN_KEY, min), (RANDOM_INT_MAX_KEY, max)] {
                if let Some(bound) = bound {
                    config.insert(key.to_owned(), bound);
                }
            }
            config.insert(TARGET_VAR_KEY.to_owned(), text("roll"));

            assert_eq!(
                CoreRandomIntRunner.card_detail(&config),
                Some(StepCardDetail::Text(expected.to_owned()))
            );
        }
    }

    mod roll {
        use super::*;

        #[rstest]
        #[case::text_bounds(cfg(text("4"), text("4")))]
        #[case::int_bounds(cfg(Variant::Int(4), Variant::Int(4)))]
        #[case::templated_bounds(cfg(text("%lo%"), text("%hi%")))]
        #[tokio::test]
        async fn equal_bounds_produce_exactly_that_value(#[case] config: SubActionConfig) {
            let (_, produced) = run(&config).await;

            assert_eq!(
                produced.as_ref().and_then(|stack| stack.get("roll")),
                Some(&Variant::Int(4))
            );
        }

        #[tokio::test]
        async fn always_lands_inside_inclusive_range() {
            for _ in 0..200 {
                let (_, produced) = run(&cfg(text("-1"), text("1"))).await;
                let roll = produced.as_ref().and_then(|stack| stack.get("roll"));

                assert!(matches!(roll, Some(Variant::Int(-1..=1))), "{roll:?}");
            }
        }

        #[rstest]
        #[case::literal(cfg(text("5"), text("4")))]
        #[case::templated(cfg(text("%lo%"), text("%low%")))]
        #[tokio::test]
        async fn fails_naming_max_when_min_above_max(#[case] config: SubActionConfig) {
            let (outcome, _) = run(&config).await;

            assert!(
                matches!(&outcome, SubActionOutcome::Failed(message) if forge_test_support::rejected_field(message) == Some("max")),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn produces_nothing_when_min_above_max() {
            let (_, produced) = run(&cfg(text("5"), text("4"))).await;
            assert!(produced.is_none());
        }
    }

    mod check_config {
        use super::*;

        #[rstest]
        #[case::text(text("5"), text("4"), 5)]
        #[case::negative_int(Variant::Int(-3), Variant::Int(-4), -3)]
        fn refuses_literal_bounds_out_of_order(
            #[case] min: Variant,
            #[case] max: Variant,
            #[case] floor: i64,
        ) {
            assert_eq!(
                CoreRandomIntRunner.check_config(&cfg(min, max), Interpolation::Deferred),
                Err(max_below(floor))
            );
        }

        #[test]
        fn admits_equal_literal_bounds() {
            assert_eq!(
                CoreRandomIntRunner
                    .check_config(&cfg(text("4"), text("4")), Interpolation::Deferred),
                Ok(())
            );
        }

        #[test]
        fn defers_templated_bound_when_editing() {
            let config = cfg(text("%lo%"), text("%low%"));

            assert_eq!(
                CoreRandomIntRunner.check_config(&config, Interpolation::Deferred),
                Ok(())
            );
        }

        #[test]
        fn refuses_templated_bounds_out_of_order_against_arguments() {
            let config = cfg(text("%lo%"), text("%low%"));
            let args = args();

            assert_eq!(
                CoreRandomIntRunner.check_config(&config, Interpolation::Against(&args)),
                Err(max_below(4))
            );
        }
    }
}
