use forge_registry::SubActionRunner;
use forge_types::{SubActionConfig, Variant, variable_references};

use forge_form_kit::{config_problem_text, config_reason_text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StepRejection {
    pub(crate) field_key: Option<String>,
    pub(crate) message: String,
}

pub(super) fn step_rejection(
    runner: &dyn SubActionRunner,
    config: &SubActionConfig,
    field_keys: &[String],
) -> Option<StepRejection> {
    let problem = runner.validate_config(config).err()?.into_config_problem();
    let deferred = match &problem.field {
        Some(key) => config.get(key).is_some_and(holds_variable_reference),
        None => config.values().any(holds_variable_reference),
    };
    if deferred {
        return None;
    }
    let field_key = problem.field.clone().filter(|key| field_keys.contains(key));
    let fields = runner.config_fields();
    let message = match field_key {
        Some(_) => config_reason_text(&problem.reason, runner.id(), &fields),
        None => config_problem_text(&problem, runner.id(), &fields),
    };
    Some(StepRejection { field_key, message })
}

fn holds_variable_reference(value: &Variant) -> bool {
    match value {
        Variant::String(text) => variable_references(text).next().is_some(),
        _ => false,
    }
}
