use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::profile as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[EventVariable::text_list(
    variables::profile::ALL_NAMES,
    fields::ALL_NAMES,
)];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const PROFILE_LIST_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::PROFILE_LIST_CHANGED,
    source: EventSource::Obs,
    label: "OBS profile list changed",
    summary: "Fires when profiles are added or removed in OBS.",
    search_text: "obs profile list changed added removed",
    icon: "settings",
    prefix: event_kinds::PROFILE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::PROFILE_LIST_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_PROFILE_LIST_CHANGE),
    config_fields: no_config_fields,
    variables,
};
