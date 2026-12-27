use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::{event_kinds, messages, trigger_ids};

const VARIABLES: &[EventVariable] = &[];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const CONNECTION_CONNECTED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::CONNECTION_CONNECTED,
    source: EventSource::Obs,
    label: "OBS connected",
    summary: "Fires when the OBS WebSocket connection is successfully established.",
    search_text: "obs connection connected established online",
    icon: "plug-connected",
    prefix: event_kinds::CONNECTION_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::CONNECTION_CONNECTED),
    condition: TriggerCondition::Fixed(messages::CONDITION_CONNECTED),
    config_fields: no_config_fields,
    variables,
};
