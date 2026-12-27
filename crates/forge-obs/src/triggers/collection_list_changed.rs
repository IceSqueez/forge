use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::collection as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[EventVariable::text_list(
    variables::collection::ALL_NAMES,
    fields::ALL_NAMES,
)];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const COLLECTION_LIST_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::COLLECTION_LIST_CHANGED,
    source: EventSource::Obs,
    label: "OBS scene collection list changed",
    summary: "Fires when scene collections are added or removed in OBS.",
    search_text: "obs scene collection list changed added removed",
    icon: "stack-2",
    prefix: event_kinds::COLLECTION_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::COLLECTION_LIST_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_COLLECTION_LIST_CHANGE),
    config_fields: no_config_fields,
    variables,
};
