use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const FACE_FOUND: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::TRACKING_FACE_FOUND,
    source: EventSource::VTube,
    label: "VTube Studio face found",
    summary: "Fires when VTube Studio starts tracking a face.",
    search_text: "vtube tracking face found detected webcam",
    icon: "eye",
    prefix: event_kinds::TRACKING_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::TRACKING_FACE_FOUND),
    condition: TriggerCondition::Fixed(messages::CONDITION_FACE_FOUND),
    config_fields: no_config_fields,
    variables: families::tracking_variables,
};
