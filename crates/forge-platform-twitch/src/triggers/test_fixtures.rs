use forge_events::{Event, EventSource};
use forge_registry::TriggerKindDescriptor;
use forge_types::{ArgStack, TriggerConfig, Variant};

pub(super) fn twitch_event(kind: &str, payload: serde_json::Value) -> Event {
    Event::new(EventSource::Twitch, kind, payload)
}

pub(super) fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

pub(super) fn texts(values: &[&str]) -> Variant {
    Variant::Array(values.iter().map(|value| text(value)).collect())
}

pub(super) fn stack_of(
    descriptor: &dyn TriggerKindDescriptor,
    payload: serde_json::Value,
) -> ArgStack {
    let kind = descriptor.event_filter().kind_prefix.unwrap_or_default();
    descriptor.build_arg_stack(&twitch_event(&kind, payload))
}

type Published = Vec<(String, Option<Variant>)>;

pub(super) fn published(stack: &ArgStack, expected: &[(&str, Variant)]) -> (Published, Published) {
    let actual = expected
        .iter()
        .map(|(name, _)| ((*name).to_owned(), stack.get(name).cloned()))
        .collect();
    let wanted = expected
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Some(value.clone())))
        .collect();
    (actual, wanted)
}

pub(super) fn config(pairs: &[(&str, Variant)]) -> TriggerConfig {
    let mut cfg = TriggerConfig::new();
    for (key, value) in pairs {
        cfg.insert((*key).to_owned(), value.clone());
    }
    cfg
}
