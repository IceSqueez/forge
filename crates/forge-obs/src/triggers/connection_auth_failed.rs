use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::connection as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[EventVariable::text(
    variables::connection::ERROR_MESSAGE,
    fields::ERROR_MESSAGE,
)];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const CONNECTION_AUTH_FAILED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::CONNECTION_AUTH_FAILED,
    source: EventSource::Obs,
    label: "OBS authentication failed",
    summary: "Fires when the OBS WebSocket connection is rejected due to authentication failure.",
    search_text: "obs connection auth failed password wrong rejected",
    icon: "shield-x",
    prefix: event_kinds::CONNECTION_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::CONNECTION_AUTH_FAILED),
    condition: TriggerCondition::Fixed(messages::CONDITION_AUTHENTICATION_FAILED),
    config_fields: no_config_fields,
    variables,
};
