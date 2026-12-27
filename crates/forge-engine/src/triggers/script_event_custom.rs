use forge_events::{CUSTOM_EVENT_PREFIX, Event, EventSource};
use forge_registry::{
    EventFilter, FormField, KindPlatformContract, TriggerCatalogEntry, TriggerCategory,
    TriggerKindDescriptor,
};
use forge_types::{ArgStack, TriggerConfig, UserText, Variant};

use crate::engine_messages;

pub const EVENT_NAME_KEY: &str = "event_name";

pub(crate) struct ScriptEventCustomDescriptor;

impl TriggerCatalogEntry for ScriptEventCustomDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Core
    }

    fn label(&self) -> &str {
        "Custom Script Event"
    }

    fn summary(&self) -> &str {
        "Fires when an emit-event step or a connected WebSocket client sends a named custom event"
    }

    fn search_text(&self) -> &str {
        "script event custom rhai code trigger"
    }

    fn icon_name(&self) -> &str {
        "bolt"
    }
}

impl TriggerKindDescriptor for ScriptEventCustomDescriptor {
    fn id(&self) -> &str {
        "script.event.custom"
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::Universal
    }

    fn default_config(&self) -> TriggerConfig {
        let mut cfg = TriggerConfig::new();
        cfg.insert(EVENT_NAME_KEY.to_owned(), Variant::String(String::new()));
        cfg
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![FormField::Text {
            key: EVENT_NAME_KEY,
            label: "Event Name",
            placeholder: "my_event",
        }]
    }

    fn condition_display(&self, config: &TriggerConfig) -> UserText {
        config
            .get(EVENT_NAME_KEY)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(
                || engine_messages::CONDITION_ANY_EVENT.into(),
                |event| engine_messages::condition_event(event).into(),
            )
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Server),
            kind_prefix: Some(CUSTOM_EVENT_PREFIX.to_owned()),
        }
    }

    fn matches_trigger(&self, config: &TriggerConfig, event: &Event) -> bool {
        let event_name = match event.kind.strip_prefix(CUSTOM_EVENT_PREFIX) {
            Some(n) => n,
            None => return false,
        };
        let configured_name = config
            .get(EVENT_NAME_KEY)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        configured_name.is_empty() || configured_name == event_name
    }

    fn build_arg_stack(&self, event: &Event) -> ArgStack {
        let Some(obj) = event.payload.as_object() else {
            return ArgStack::new();
        };
        obj.iter()
            .filter_map(|(k, v)| Variant::from_json(v.clone()).ok().map(|vv| (k.clone(), vv)))
            .fold(ArgStack::new(), |stack, (k, v)| stack.set(k, v))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn custom_event(kind: &str) -> Event {
        Event::new(EventSource::Server, kind, serde_json::Value::Null)
    }

    fn named(event_name: &str) -> TriggerConfig {
        TriggerConfig::from([(
            EVENT_NAME_KEY.to_owned(),
            Variant::String(event_name.to_owned()),
        )])
    }

    mod matches_trigger {
        use super::*;

        #[rstest]
        #[case::absent(TriggerConfig::new())]
        #[case::empty(named(""))]
        #[case::spaces(named("   "))]
        #[case::tab_newline(named("\t\n"))]
        fn fires_on_every_custom_event_when_name_unset(#[case] config: TriggerConfig) {
            assert!(
                ScriptEventCustomDescriptor.matches_trigger(&config, &custom_event("custom.raid"))
            );
        }

        #[rstest]
        #[case::exact_name("custom.raid", true)]
        #[case::longer_name("custom.raids", false)]
        #[case::bare_namespace("custom.", false)]
        fn padded_name_fires_only_on_that_name(#[case] kind: &str, #[case] fires: bool) {
            assert_eq!(
                ScriptEventCustomDescriptor.matches_trigger(&named("  raid "), &custom_event(kind)),
                fires
            );
        }

        #[test]
        fn blank_name_ignores_event_outside_custom_namespace() {
            assert!(
                !ScriptEventCustomDescriptor.matches_trigger(&named(""), &custom_event("raid"))
            );
        }
    }

    mod condition_display {
        use super::*;

        #[rstest]
        #[case::padded_name("  raid ", UserText::from(engine_messages::condition_event("raid")))]
        #[case::blank_name("   ", engine_messages::CONDITION_ANY_EVENT.into())]
        fn shows_trimmed_name_or_any_event(#[case] configured: &str, #[case] expected: UserText) {
            assert_eq!(
                ScriptEventCustomDescriptor.condition_display(&named(configured)),
                expected
            );
        }
    }
}
