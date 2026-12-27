use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::hotkey as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::hotkey::NAME, fields::HOTKEY_NAME),
    EventVariable::text(variables::hotkey::ID, fields::HOTKEY_ID),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const HOTKEY_TRIGGERED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::HOTKEY_TRIGGERED,
    source: EventSource::VTube,
    label: "VTube Studio hotkey triggered",
    summary: "Fires when a VTube Studio hotkey is activated.",
    search_text: "vtube hotkey triggered activated shortcut",
    icon: "zap",
    prefix: event_kinds::HOTKEY_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::HOTKEY_TRIGGERED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_HOTKEY),
    config_fields: no_config_fields,
    variables,
};
