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

pub(crate) const SCENE_COLLECTION_CHANGING: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::COLLECTION_CHANGING,
    source: EventSource::Obs,
    label: "OBS scene collection changing",
    summary: "Fires when OBS begins switching to a different scene collection.",
    search_text: "obs scene collection changing switching",
    icon: "stack-2",
    prefix: event_kinds::COLLECTION_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::COLLECTION_CHANGING),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_SCENE_COLLECTION),
    config_fields: no_config_fields,
    variables,
};
