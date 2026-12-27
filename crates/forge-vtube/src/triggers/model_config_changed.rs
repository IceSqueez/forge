use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const MODEL_CONFIG_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::MODEL_CONFIG_CHANGED,
    source: EventSource::VTube,
    label: "VTube Studio model config changed",
    summary: "Fires when the configuration of the active VTube Studio model changes.",
    search_text: "vtube model config changed settings avatar",
    icon: "settings",
    prefix: event_kinds::MODEL_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::MODEL_CONFIG_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_MODEL),
    config_fields: no_config_fields,
    variables: families::model_variables,
};
