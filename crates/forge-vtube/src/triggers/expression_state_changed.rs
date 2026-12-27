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
