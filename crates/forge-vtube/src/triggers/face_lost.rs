use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const FACE_LOST: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::TRACKING_FACE_LOST,
    source: EventSource::VTube,
    label: "VTube Studio face lost",
    summary: "Fires when VTube Studio stops tracking a face.",
    search_text: "vtube tracking face lost out of frame webcam",
    icon: "eye-off",
    prefix: event_kinds::TRACKING_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::TRACKING_FACE_LOST),
    condition: TriggerCondition::Fixed(messages::CONDITION_FACE_LOST),
    config_fields: no_config_fields,
    variables: families::tracking_variables,
};
