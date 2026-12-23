use forge_registry::{ConfigProblem, ConfigReason, FormField};
use forge_types::{MessageArg, VerbatimText};

use crate::form_kit::config_field_label::form_field_label;
use crate::shared::user_text::resolve_message;

const FIELD_NAME_JOINER: &str = ", ";

pub(crate) fn config_problem_text(
    problem: &ConfigProblem,
    kind_id: &str,
    fields: &[FormField],
) -> String {
    resolve_message(&problem.message(|keys| field_names(keys, kind_id, fields))).inline()
}

pub(crate) fn config_reason_text(
    reason: &ConfigReason,
    kind_id: &str,
    fields: &[FormField],
) -> String {
    resolve_message(&reason.message(|keys| field_names(keys, kind_id, fields))).inline()
}

fn field_names(keys: &[String], kind_id: &str, fields: &[FormField]) -> MessageArg {
    let names: Vec<String> = keys
        .iter()
        .map(|key| form_field_label(kind_id, fields, key).unwrap_or_else(|| key.clone()))
        .collect();
    VerbatimText::new(names.join(FIELD_NAME_JOINER)).into()
}
