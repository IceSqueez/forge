use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::collection as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[EventVariable::text(
    variables::collection::NAME,
    fields::COLLECTION_NAME,
)];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SCENE_COLLECTION_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::COLLECTION_CHANGED,
    source: EventSource::Obs,
    label: "OBS scene collection changed",
    summary: "Fires after OBS finishes switching to a different scene collection.",
    search_text: "obs scene collection changed switched",
    icon: "stack-2",
    prefix: event_kinds::COLLECTION_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::COLLECTION_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_SCENE_COLLECTION),
    config_fields: no_config_fields,
    variables,
};
