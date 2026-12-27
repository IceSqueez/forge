use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::connection as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::connection::REASON, fields::REASON),
    EventVariable::text(variables::connection::DETAIL, fields::DETAIL),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const CONNECTION_DISCONNECTED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::CONNECTION_DISCONNECTED,
    source: EventSource::Obs,
    label: "OBS disconnected",
    summary: "Fires when the OBS WebSocket connection is lost.",
    search_text: "obs connection disconnected lost dropped offline",
    icon: "plug-x",
    prefix: event_kinds::CONNECTION_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::CONNECTION_DISCONNECTED),
    condition: TriggerCondition::Fixed(messages::CONDITION_DISCONNECTED),
    config_fields: no_config_fields,
    variables,
};
