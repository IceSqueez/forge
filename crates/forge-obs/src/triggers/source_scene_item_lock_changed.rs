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
    EventVariable::flag(variables::source::IS_LOCKED, fields::IS_LOCKED),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SOURCE_SCENE_ITEM_LOCK_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SOURCE_LOCK_CHANGED,
    source: EventSource::Obs,
    label: "OBS scene item lock changed",
    summary: "Fires when a scene item's lock state is toggled in OBS.",
    search_text: "obs source scene item lock locked unlock",
    icon: "lock",
    prefix: event_kinds::SOURCE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::SOURCE_LOCK_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_SCENE_ITEM_LOCK_CHANGE),
    config_fields: no_config_fields,
    variables,
};
