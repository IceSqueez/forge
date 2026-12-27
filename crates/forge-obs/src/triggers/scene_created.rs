use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::scene as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[EventVariable::text(
    variables::scene::NAME,
    fields::SCENE_NAME,
)];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SCENE_CREATED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SCENE_CREATED,
    source: EventSource::Obs,
    label: "OBS scene created",
    summary: "Fires when a new scene is created in OBS.",
    search_text: "obs scene created added new",
    icon: "layout-grid",
    prefix: event_kinds::SCENE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::SCENE_CREATED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_SCENE_CREATED),
    config_fields: no_config_fields,
    variables,
};
