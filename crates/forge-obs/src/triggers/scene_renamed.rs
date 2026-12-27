use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::scene as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::scene::NAME_OLD, fields::SCENE_NAME_OLD),
    EventVariable::text(variables::scene::NAME_NEW, fields::SCENE_NAME_NEW),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SCENE_RENAMED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SCENE_RENAMED,
    source: EventSource::Obs,
    label: "OBS scene renamed",
    summary: "Fires when a scene is renamed in OBS.",
    search_text: "obs scene renamed name changed",
    icon: "layout-grid",
    prefix: event_kinds::SCENE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::SCENE_RENAMED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_SCENE_RENAMED),
    config_fields: no_config_fields,
    variables,
};
