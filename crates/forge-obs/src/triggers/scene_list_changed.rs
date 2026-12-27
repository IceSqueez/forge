use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::scene as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[EventVariable::text_list(
    variables::scene::ALL_NAMES,
    fields::ALL_NAMES,
)];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SCENE_LIST_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SCENE_LIST_CHANGED,
    source: EventSource::Obs,
    label: "OBS scene list changed",
    summary: "Fires when scenes are added, removed, or reordered in OBS.",
    search_text: "obs scene list changed added removed reordered",
    icon: "layout-grid",
    prefix: event_kinds::SCENE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::SCENE_LIST_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_SCENE_LIST_CHANGE),
    config_fields: no_config_fields,
    variables,
};
