use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const MODEL_LOADED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::MODEL_LOADED,
    source: EventSource::VTube,
    label: "VTube Studio model loaded",
    summary: "Fires when a VTube Studio model is loaded.",
    search_text: "vtube model loaded avatar switch",
    icon: "user",
    prefix: event_kinds::MODEL_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::MODEL_LOADED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_MODEL),
    config_fields: no_config_fields,
    variables: families::model_variables,
};
