use forge_components::{ftl_id, tr_find};
use forge_registry::{SubActionRunner, TriggerKindDescriptor};

const NAME_PREFIX: &str = "kind_name_";
const SUMMARY_PREFIX: &str = "kind_summary_";

pub(crate) fn step_name(runner: &dyn SubActionRunner) -> String {
    kind_copy(NAME_PREFIX, runner.id(), runner.label())
}

pub(crate) fn listed_step_name(kind_id: &str, english: &str) -> String {
    kind_copy(NAME_PREFIX, kind_id, english)
}

pub(crate) fn step_summary(runner: &dyn SubActionRunner) -> String {
    kind_copy(SUMMARY_PREFIX, runner.id(), runner.summary())
}

pub(crate) fn trigger_name(descriptor: &dyn TriggerKindDescriptor) -> String {
    kind_copy(NAME_PREFIX, descriptor.id(), descriptor.label())
}

pub(crate) fn trigger_summary(descriptor: &dyn TriggerKindDescriptor) -> String {
    kind_copy(SUMMARY_PREFIX, descriptor.id(), descriptor.summary())
}

pub(crate) fn trigger_instance_name(
    stored: &str,
    descriptor: Option<&dyn TriggerKindDescriptor>,
) -> String {
    match descriptor {
        Some(descriptor) if stored == descriptor.label() => trigger_name(descriptor),
        _ => stored.to_owned(),
    }
}

fn kind_copy(prefix: &str, kind_id: &str, english: &str) -> String {
    tr_find(&kind_key(prefix, kind_id), None).unwrap_or_else(|| english.to_owned())
}

fn kind_key(prefix: &str, kind_id: &str) -> String {
    format!("{prefix}{}", ftl_id(kind_id))
}
