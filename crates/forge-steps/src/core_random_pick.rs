use crate::step_messages;
use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, Interpolation, LinesField, ProducedVariable,
    RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionIo, SubActionRunner,
    TypedField, VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, variable_references};
use rand::RngExt;
use rand::distr::Distribution;
use rand::distr::weighted::WeightedIndex;

const INTO_VAR_KEY: &str = "into_var";
const PICKED_VARIABLE: &str = "picked";

const ITEMS: LinesField = LinesField {
    key: "items",
    label: "Items (one per line)",
};

const WEIGHTS: LinesField = LinesField {
    key: "weights",
    label: "Weights (one per line, empty = uniform)",
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: PICKED_VARIABLE,
    default: PICKED_VARIABLE,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&ITEMS, &WEIGHTS, &INTO_VAR]);

fn written_entries(entries: Vec<Variant>) -> Vec<Variant> {
    entries
        .into_iter()
        .filter(|entry| match entry {
            Variant::String(text) => !text.trim().is_empty(),
            _ => true,
        })
        .collect()
}

fn interpolated_entries(entries: Vec<Variant>, args: &ArgStack) -> Vec<Variant> {
    entries
        .into_iter()
        .map(|entry| match entry {
            Variant::String(line) => Variant::String(args.interpolate(line.trim())),
            other => other,
        })
        .collect()
}

fn references_variable(entry: &Variant) -> bool {
    matches!(entry, Variant::String(line) if variable_references(line).next().is_some())
}

fn weight_values(entries: &[Variant]) -> Result<Vec<f64>, ConfigProblem> {
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            match entry {
                Variant::Float(weight) => Some(*weight),
                Variant::Int(weight) => Some(*weight as f64),
                Variant::String(text) => text.trim().parse::<f64>().ok(),
                _ => None,
            }
            .ok_or_else(|| {
                ConfigProblem::field(
                    WEIGHTS.key,
                    ConfigReason::Coded(step_messages::weight_not_a_number(index + 1)),
                )
            })
        })
        .collect()
}

fn weighted_choice(
    item_count: usize,
    weights: &[f64],
) -> Result<Option<WeightedIndex<f64>>, ConfigProblem> {
    if item_count == 0 {
        return Err(ConfigProblem::field(ITEMS.key, ConfigReason::Required));
    }
    if weights.is_empty() {
        return Ok(None);
    }
    if weights.len() != item_count {
        return Err(ConfigProblem::field(
            WEIGHTS.key,
            ConfigReason::Coded(step_messages::weight_count_mismatch(
                weights.len(),
                item_count,
            )),
        ));
    }
    WeightedIndex::new(weights).map(Some).map_err(|error| {
        ConfigProblem::field(
            WEIGHTS.key,
            ConfigReason::Coded(step_messages::weights_unusable(error)),
        )
    })
}

struct PickConfig {
    items: Vec<Variant>,
    weights: Option<WeightedIndex<f64>>,
    into_var: String,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<PickConfig, ConfigProblem> {
    let items = interpolated_entries(written_entries(ITEMS.read(config, args)?), args);
    let weights = weight_values(&interpolated_entries(
        written_entries(WEIGHTS.read(config, args)?),
        args,
    ))?;
    Ok(PickConfig {
        weights: weighted_choice(items.len(), &weights)?,
        items,
        into_var: INTO_VAR.read(config, args)?,
    })
}

pub(crate) struct CoreRandomPickRunner;

impl StepCatalogEntry for CoreRandomPickRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        "Random Pick"
    }
    fn summary(&self) -> &str {
        "Pick a random element from a list and store it in a variable"
    }
    fn search_text(&self) -> &str {
        "random pick choose select list element weighted"
    }
    fn icon_name(&self) -> &str {
        "dice"
    }
}

#[async_trait]
impl SubActionRunner for CoreRandomPickRunner {
    fn id(&self) -> &str {
        "core.random.pick"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        let (Some(items), Some(weights)) = (
            ITEMS.peek(config, interpolation)?,
            WEIGHTS.peek(config, interpolation)?,
        ) else {
            return Ok(());
        };
        let weights = match (interpolation, written_entries(weights)) {
            (Interpolation::Against(args), written) => interpolated_entries(written, args),
            (Interpolation::Deferred, written) if written.iter().any(references_variable) => {
                return Ok(());
            }
            (Interpolation::Deferred, written) => written,
        };
        let weights = weight_values(&weights)?;
        weighted_choice(written_entries(items).len(), &weights).map(|_| ())
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: None,
                label: "Picked item".to_owned(),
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
        let PickConfig {
            mut items,
            weights,
            into_var,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let index = match weights {
            Some(distribution) => distribution.sample(&mut rand::rng()),
            None => rand::rng().random_range(0..items.len()),
        };
        let picked = items.swap_remove(index);
        let stack = ctx.arg_stack.clone().set(into_var, picked);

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

    fn str_array(items: &[&str]) -> Variant {
        Variant::Array(
            items
                .iter()
                .map(|s| Variant::String((*s).to_owned()))
                .collect(),
        )
    }

    fn cfg(items: Variant, into: &str) -> SubActionConfig {
        let mut c = SubActionConfig::new();
        c.insert("items".to_owned(), items);
        c.insert("into_var".to_owned(), Variant::String(into.to_owned()));
        c
    }

    fn with_weights(mut cfg: SubActionConfig, weights: Variant) -> SubActionConfig {
        cfg.insert("weights".to_owned(), weights);
        cfg
    }

    async fn run(
        runner: &CoreRandomPickRunner,
        cfg: &SubActionConfig,
    ) -> (SubActionOutcome, Option<ArgStack>) {
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        let (telemetry, produced) = runner.execute(cfg, &ctx).await;
        (telemetry.outcome, produced)
    }

    fn weighted_cfg(weights: &str) -> SubActionConfig {
        with_weights(
            cfg(Variant::String("a\nb".to_owned()), "chosen"),
            Variant::String(weights.to_owned()),
        )
    }

    fn weight_problem(position: usize) -> Result<(), ConfigProblem> {
        Err(ConfigProblem::field(
            "weights",
            ConfigReason::Coded(crate::step_messages::weight_not_a_number(position)),
        ))
    }

    mod pick {
        use super::*;

        #[rstest]
        #[case::array(str_array(&["a", "b", "c"]), ["a", "b", "c"])]
        #[case::text_lines(Variant::String("x\ny\nz".to_owned()), ["x", "y", "z"])]
        #[tokio::test]
        async fn always_produces_member_of_source_list(
            #[case] items: Variant,
            #[case] expected_set: [&str; 3],
        ) {
            let cfg = cfg(items, "chosen");
            for _ in 0..200 {
                let (_, produced) = run(&CoreRandomPickRunner, &cfg).await;
                let picked = produced.unwrap().get("chosen").unwrap().clone();
                assert!(
                    matches!(&picked, Variant::String(s) if expected_set.contains(&s.as_str())),
                    "picked outside source set: {picked:?}"
                );
            }
        }

        #[rstest]
        #[case::first("1\n0", "hi Ann")]
        #[case::second("0\n1", "bye")]
        #[tokio::test]
        async fn text_items_are_trimmed_with_arguments_substituted(
            #[case] weights: &str,
            #[case] expected: &str,
        ) {
            let stack = ArgStack::new().set("name".to_owned(), Variant::String("Ann".to_owned()));
            let cfg = with_weights(
                cfg(
                    Variant::String("  hi %name%  \n\n\t bye \t".to_owned()),
                    "chosen",
                ),
                Variant::String(weights.to_owned()),
            );
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
            let (_, produced) = CoreRandomPickRunner.execute(&cfg, &ctx).await;
            assert_eq!(
                produced.unwrap().get("chosen"),
                Some(&Variant::String(expected.to_owned()))
            );
        }

        #[tokio::test]
        async fn blank_target_var_fails_instead_of_writing_default_name() {
            let (outcome, _) = run(&CoreRandomPickRunner, &cfg(str_array(&["only"]), "")).await;
            assert!(
                matches!(&outcome, SubActionOutcome::Failed(m) if forge_test_support::is_field_problem(m, "into_var", "config.required")),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::empty_items(cfg(Variant::Array(vec![]), "chosen"))]
        #[case::weights_length_mismatch(with_weights(
            cfg(str_array(&["a", "b"]), "chosen"),
            Variant::Array(vec![Variant::Float(1.0)])
        ))]
        #[case::all_zero_weights(with_weights(
            cfg(str_array(&["a", "b"]), "chosen"),
            Variant::Array(vec![Variant::Float(0.0), Variant::Float(0.0)])
        ))]
        #[case::blank_target_var(cfg(str_array(&["only"]), ""))]
        #[tokio::test]
        async fn failure_produces_no_variables(#[case] cfg: SubActionConfig) {
            let (outcome, produced) = run(&CoreRandomPickRunner, &cfg).await;
            assert!(matches!(outcome, SubActionOutcome::Failed(_)));
            assert!(produced.is_none());
        }
    }

    mod weights {
        use super::*;

        #[rstest]
        #[case::float(Variant::Array(vec![Variant::Float(0.0), Variant::Float(1.0)]))]
        #[case::integer(Variant::Array(vec![Variant::Int(0), Variant::Int(3)]))]
        #[tokio::test]
        async fn zero_weight_is_never_selected(#[case] weights: Variant) {
            let cfg = with_weights(cfg(str_array(&["never", "always"]), "chosen"), weights);
            for _ in 0..100 {
                let (_, produced) = run(&CoreRandomPickRunner, &cfg).await;
                assert_eq!(
                    produced.unwrap().get("chosen"),
                    Some(&Variant::String("always".to_owned()))
                );
            }
        }

        #[tokio::test]
        async fn substituted_from_scope_steer_pick() {
            let stack = ArgStack::new()
                .set("never".to_owned(), Variant::Int(0))
                .set("always".to_owned(), Variant::String("2".to_owned()));
            let cfg = weighted_cfg("%never%\n%always%");
            for _ in 0..50 {
                let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
                let (_, produced) = CoreRandomPickRunner.execute(&cfg, &ctx).await;
                assert_eq!(
                    produced.unwrap().get("chosen"),
                    Some(&Variant::String("b".to_owned()))
                );
            }
        }

        #[rstest]
        #[case::text(with_weights(
            cfg(Variant::String("a\nb\nc".to_owned()), "chosen"),
            Variant::String("1\n\n  abc  \n2".to_owned())
        ))]
        #[case::array(with_weights(
            cfg(str_array(&["a", "b", "c"]), "chosen"),
            Variant::Array(vec![
                Variant::Int(1),
                Variant::String("abc".to_owned()),
                Variant::Int(2),
            ])
        ))]
        #[tokio::test]
        async fn non_numeric_fails_naming_its_position(#[case] cfg: SubActionConfig) {
            let (outcome, _) = run(&CoreRandomPickRunner, &cfg).await;
            assert_eq!(
                outcome,
                SubActionOutcome::Failed(forge_registry::step_problem(
                    "core.random.pick",
                    &ConfigProblem::field(
                        "weights",
                        ConfigReason::Coded(crate::step_messages::weight_not_a_number(2))
                    )
                ))
            );
        }

        #[test]
        fn referenced_weight_is_deferred_when_editing() {
            assert_eq!(
                CoreRandomPickRunner.check_config(&weighted_cfg("%w%\n1"), Interpolation::Deferred),
                Ok(())
            );
        }

        #[test]
        fn literal_non_numeric_weight_is_refused_when_editing() {
            assert_eq!(
                CoreRandomPickRunner.check_config(&weighted_cfg("abc\n1"), Interpolation::Deferred),
                weight_problem(1)
            );
        }

        #[rstest]
        #[case::numeric(Variant::Int(3), Ok(()))]
        #[case::wordy(Variant::String("abc".to_owned()), weight_problem(1))]
        fn substituted_weight_is_checked_against_arguments(
            #[case] value: Variant,
            #[case] expected: Result<(), ConfigProblem>,
        ) {
            let args = ArgStack::new().set("w".to_owned(), value);
            assert_eq!(
                CoreRandomPickRunner
                    .check_config(&weighted_cfg("%w%\n1"), Interpolation::Against(&args)),
                expected
            );
        }
    }
}
