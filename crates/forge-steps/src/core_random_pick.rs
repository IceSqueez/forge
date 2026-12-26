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
