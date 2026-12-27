use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::{event_kinds, messages, trigger_ids};

pub(crate) const VIRTUALCAM_STARTED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::VIRTUALCAM_STARTED,
    source: EventSource::Obs,
    label: "OBS virtual camera started",
    summary: "Fires when the OBS virtual camera output becomes active.",
    search_text: "obs virtual camera started active on",
    icon: "camera",
    prefix: event_kinds::VIRTUALCAM_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::VIRTUALCAM_STARTED),
    condition: TriggerCondition::Fixed(messages::CONDITION_VIRTUAL_CAMERA_STARTED),
    config_fields: no_config_fields,
    variables: families::virtualcam_variables,
};
