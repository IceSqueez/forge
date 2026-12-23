use forge_components::{TrArgs, ftl_id, tr_find, tr_lookup};

use crate::shared::step_field_copy::scoped_copy;

const OPTION_PREFIX: &str = "opt_";
const DURATION_SECONDS_KEY: &str = "duration_seconds";
const SECONDS_LABEL_KEY: &str = "opt_duration_seconds_value";

pub(crate) fn option_label(kind_id: &str, key: &str, option: &str) -> String {
    seconds_label(key, option)
        .or_else(|| scoped_copy(OPTION_PREFIX, kind_id, &field_option(key, option)))
        .unwrap_or_else(|| option.to_owned())
}

pub(crate) fn shared_option_label(key: &str, option: &str) -> String {
    let id = format!("{OPTION_PREFIX}{}", field_option(key, option));
    tr_find(&ftl_id(&id), None).unwrap_or_else(|| option.to_owned())
}

fn field_option(key: &str, option: &str) -> String {
    format!("{key}__{option}")
}

fn seconds_label(key: &str, option: &str) -> Option<String> {
    (key == DURATION_SECONDS_KEY && option.parse::<u32>().is_ok()).then(|| {
        let args = TrArgs::new().set("seconds", option.to_owned());
        tr_lookup(SECONDS_LABEL_KEY, Some(&args))
    })
}
