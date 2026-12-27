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
    EventVariable::flag(variables::source::IS_VISIBLE, fields::IS_VISIBLE),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SOURCE_SCENE_ITEM_VISIBILITY_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SOURCE_VISIBILITY_CHANGED,
    source: EventSource::Obs,
    label: "OBS scene item visibility changed",
    summary: "Fires when a scene item's visibility is toggled in OBS.",
    search_text: "obs source scene item visible hidden show hide visibility",
    icon: "eye",
    prefix: event_kinds::SOURCE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::SOURCE_VISIBILITY_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_SCENE_ITEM_VISIBILITY_CHANGE),
    config_fields: no_config_fields,
    variables,
};
