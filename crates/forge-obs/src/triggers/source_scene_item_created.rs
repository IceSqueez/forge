use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::source as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::scene::NAME, fields::SCENE_NAME),
    EventVariable::text(variables::source::NAME, fields::SOURCE_NAME),
    EventVariable::int(variables::source::ITEM_ID, fields::ITEM_ID),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SOURCE_SCENE_ITEM_CREATED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SOURCE_SCENE_ITEM_CREATED,
    source: EventSource::Obs,
    label: "OBS scene item added",
    summary: "Fires when a source is added to a scene in OBS.",
    search_text: "obs scene item source added new",
    icon: "plus-circle",
    prefix: event_kinds::SOURCE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::SOURCE_SCENE_ITEM_CREATED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_SCENE_ITEM_ADDED),
    config_fields: no_config_fields,
    variables,
};
