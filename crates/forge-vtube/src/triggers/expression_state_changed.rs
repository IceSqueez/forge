use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::expression as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::expression::FILE, fields::EXPRESSION_FILE),
    EventVariable::flag(variables::expression::IS_ACTIVE, fields::IS_ACTIVE),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const EXPRESSION_STATE_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::EXPRESSION_STATE_CHANGED,
    source: EventSource::VTube,
    label: "VTube Studio expression state changed",
    summary: "Fires when a VTube Studio expression is activated or deactivated.",
    search_text: "vtube expression state changed activated deactivated",
    icon: "smile",
    prefix: event_kinds::EXPRESSION_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::EXPRESSION_STATE_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_EXPRESSION),
    config_fields: no_config_fields,
    variables,
};

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::Event;
    use forge_registry::TriggerKindDescriptor;
    use forge_types::{TriggerConfig, Variant};
    use serde_json::json;

    fn event(kind: &str, payload: serde_json::Value) -> Event {
        Event::new(EventSource::VTube, kind, payload)
    }

    #[test]
    fn matches_only_the_exact_state_changed_kind() {
        let d = EXPRESSION_STATE_CHANGED;
        let cfg = TriggerConfig::new();
        assert!(d.matches_trigger(&cfg, &event("vtube.expression.state_changed", json!({}))));
        assert!(!d.matches_trigger(&cfg, &event("vtube.expression.other", json!({}))));
        assert!(!d.matches_trigger(&cfg, &event("vtube.hotkey.triggered", json!({}))));
    }

    #[test]
    fn build_arg_stack_maps_expression_payload_keys() {
        let stack = EXPRESSION_STATE_CHANGED.build_arg_stack(&event(
            "vtube.expression.state_changed",
            json!({ "expression_file": "Smile.exp3.json", "is_active": true }),
        ));
        assert_eq!(
            stack.get("vtube.expression.file"),
            Some(&Variant::String("Smile.exp3.json".to_owned()))
        );
        assert_eq!(
            stack.get("vtube.expression.is_active"),
            Some(&Variant::Bool(true))
        );
    }
}
