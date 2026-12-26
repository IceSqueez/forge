use crate::common;

use forge_registry::{CodeKind, FormField};
use forge_types::Variant;

fn code_fields(fields: Vec<FormField>) -> Vec<(&'static str, CodeKind)> {
    fields
        .into_iter()
        .flat_map(|field| match field {
            FormField::Code { key, kind, .. } => vec![(key, kind)],
            FormField::Optional { inner, .. } => code_fields(vec![*inner]),
            _ => Vec::new(),
        })
        .collect()
}

#[tokio::test]
async fn only_condition_and_value_fields_edit_as_expressions_and_the_inline_body_as_a_script() {
    let registry = common::core_steps().await;

    let mut roster: Vec<(String, &str, CodeKind)> = registry
        .all()
        .flat_map(|runner| {
            let kind_id = runner.id().to_owned();
            code_fields(runner.config_fields())
                .into_iter()
                .map(move |(key, kind)| (kind_id.clone(), key, kind))
        })
        .collect();
    roster.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));

    let expected = [
        ("core.logic.if_then_else", "condition", CodeKind::Expression),
        ("core.logic.loop", "while_condition", CodeKind::Expression),
        ("core.logic.wait_until", "condition", CodeKind::Expression),
        ("core.math.evaluate", "expression", CodeKind::Expression),
        ("script.run.inline", "body", CodeKind::Script),
    ]
    .map(|(kind_id, key, kind)| (kind_id.to_owned(), key, kind));
    assert_eq!(roster, expected);
}

fn text_field_keys(fields: Vec<FormField>) -> Vec<&'static str> {
    fields
        .into_iter()
        .flat_map(|field| match field {
            FormField::Text { key, .. } | FormField::TextArea { key, .. } => vec![key],
            FormField::Optional { inner, .. } => text_field_keys(vec![*inner]),
            _ => Vec::new(),
        })
        .collect()
}

#[tokio::test]
async fn text_edited_fields_default_to_text_so_a_new_step_opens_without_rendered_containers() {
    let registry = common::core_steps().await;
    let offenders: Vec<String> = registry
        .all()
        .flat_map(|runner| {
            let defaults = runner.default_config();
            let kind_id = runner.id().to_owned();
            text_field_keys(runner.config_fields())
                .into_iter()
                .filter_map(move |key| match defaults.get(key) {
                    None | Some(Variant::String(_)) => None,
                    Some(other) => Some(format!("{kind_id} `{key}` = {other:?}")),
                })
        })
        .collect();
    assert!(offenders.is_empty(), "{offenders:?}");
}
