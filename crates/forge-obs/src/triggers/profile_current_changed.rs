use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::profile as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[EventVariable::text(
    variables::profile::NAME,
    fields::PROFILE_NAME,
)];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const PROFILE_CURRENT_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::PROFILE_CURRENT_CHANGED,
    source: EventSource::Obs,
    label: "OBS profile changed",
    summary: "Fires when OBS finishes switching to a different profile.",
    search_text: "obs profile changed switched current",
    icon: "settings",
    prefix: event_kinds::PROFILE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::PROFILE_CURRENT_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_PROFILE),
    config_fields: no_config_fields,
    variables,
};
