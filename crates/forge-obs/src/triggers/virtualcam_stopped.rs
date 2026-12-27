use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::{event_kinds, messages, trigger_ids};

pub(crate) const VIRTUALCAM_STOPPED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::VIRTUALCAM_STOPPED,
    source: EventSource::Obs,
    label: "OBS virtual camera stopped",
    summary: "Fires when the OBS virtual camera output has fully stopped.",
    search_text: "obs virtual camera stopped off disabled",
    icon: "camera-off",
    prefix: event_kinds::VIRTUALCAM_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::VIRTUALCAM_STOPPED),
    condition: TriggerCondition::Fixed(messages::CONDITION_VIRTUAL_CAMERA_STOPPED),
    config_fields: no_config_fields,
    variables: families::virtualcam_variables,
};
