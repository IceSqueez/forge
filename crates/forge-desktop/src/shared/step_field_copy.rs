use forge_components::{ftl_id, tr_find};

pub(crate) const LABEL_PREFIX: &str = "field_label_";
pub(crate) const OPTIONAL_PREFIX: &str = "field_optional_";
const KIND_NAMESPACE_SEPARATOR: char = '.';

pub(crate) fn step_field_label(kind_id: &str, key: &str) -> String {
    [LABEL_PREFIX, OPTIONAL_PREFIX]
        .iter()
        .find_map(|prefix| scoped_copy(prefix, kind_id, key))
        .map_or_else(|| key.to_owned(), |label| short_label(&label))
}

pub(crate) fn scoped_copy(prefix: &str, kind_id: &str, key: &str) -> Option<String> {
    let namespace = kind_id
        .split_once(KIND_NAMESPACE_SEPARATOR)
        .map_or(kind_id, |(namespace, _)| namespace);
    [
        format!("{prefix}{kind_id}__{key}"),
        format!("{prefix}{namespace}__{key}"),
        format!("{prefix}{key}"),
    ]
    .iter()
    .find_map(|id| tr_find(&ftl_id(id), None))
}

pub(crate) fn short_label(label: &str) -> String {
    label
        .split_once(" (")
        .map_or(label, |(name, _)| name)
        .trim()
        .to_owned()
}
