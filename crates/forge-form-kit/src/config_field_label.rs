use forge_components::tr;
use forge_platform_core::{SENDER_FIELD, SenderPreference};
use forge_registry::CHAT_SEND_KIND_ID;
use forge_registry::FormField;
use gpui::SharedString;

use crate::config_form::ConfigField;
use forge_ui_base::{LABEL_PREFIX, OPTIONAL_PREFIX, scoped_copy, short_label};

const PLACEHOLDER_PREFIX: &str = "field_placeholder_";
const PLATFORM_NEUTRAL_SENDER_STEPS: [&str; 1] = [CHAT_SEND_KIND_ID];

pub fn config_field_labels(kind_id: &str, spec: &FormField, out: &mut Vec<SharedString>) {
    out.push(field_label(kind_id, spec).into());
    if let FormField::Optional { inner, .. } = spec {
        config_field_labels(kind_id, inner, out);
    }
}

pub fn row_label(labels: &[SharedString], index: usize, field: &ConfigField) -> SharedString {
    labels
        .get(index)
        .cloned()
        .unwrap_or_else(|| SharedString::from(field.key().to_owned()))
}

pub fn form_field_label(kind_id: &str, fields: &[FormField], key: &str) -> Option<String> {
    fields
        .iter()
        .find_map(|spec| declaring_spec(spec, key))
        .map(|spec| short_label(&field_label(kind_id, spec)))
        .filter(|label| !label.is_empty())
}

pub fn field_label(kind_id: &str, spec: &FormField) -> String {
    scoped_copy(copy_prefix(spec), kind_id, spec.key()).unwrap_or_else(|| spec.label().to_owned())
}

fn copy_prefix(spec: &FormField) -> &'static str {
    match spec {
        FormField::Optional { .. } => OPTIONAL_PREFIX,
        _ => LABEL_PREFIX,
    }
}

pub fn field_placeholder(kind_id: &str, key: &str, english: &str) -> String {
    if english.is_empty() {
        return String::new();
    }
    scoped_copy(PLACEHOLDER_PREFIX, kind_id, key).unwrap_or_else(|| english.to_owned())
}

pub fn sender_field_helper(kind_id: &str, key: &str) -> Option<String> {
    (key == SENDER_FIELD && PLATFORM_NEUTRAL_SENDER_STEPS.contains(&kind_id))
        .then(|| tr!("sender_field_twitch_only_helper"))
}

pub fn sender_bot_warning(kind_id: &str, key: &str, selected: &str) -> Option<String> {
    (key == SENDER_FIELD
        && PLATFORM_NEUTRAL_SENDER_STEPS.contains(&kind_id)
        && selected == SenderPreference::BotOnly.as_str())
    .then(|| tr!("sender_bot_posts_as_streamer_warning"))
}

fn declaring_spec<'a>(spec: &'a FormField, key: &str) -> Option<&'a FormField> {
    match spec {
        FormField::Optional { inner, .. } => {
            declaring_spec(inner, key).or_else(|| (spec.key() == key).then_some(spec))
        }
        FormField::UnitAmount { unit_key, .. } if *unit_key == key => Some(spec),
        _ => (spec.key() == key).then_some(spec),
    }
}
