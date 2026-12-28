use super::families;
use forge_events::Event;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};
use forge_types::TriggerConfig;

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

fn matches(_config: &TriggerConfig, event: &Event) -> bool {
    event.kind.starts_with(event_kinds::VIRTUALCAM_PREFIX)
}

pub(crate) const VIRTUALCAM_STATUS_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::VIRTUALCAM_STATUS_CHANGED,
    source: EventSource::Obs,
    label: "OBS virtual camera state changed",
    summary: "Fires on any virtual camera state transition (starting, started, stopping, stopped).",
    search_text: "obs virtual camera state changed any transition lifecycle",
    icon: "camera",
    prefix: event_kinds::VIRTUALCAM_PREFIX,
    matcher: TriggerMatcher::Custom(matches),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_VIRTUAL_CAMERA_STATE_CHANGE),
    config_fields: no_config_fields,
    variables: families::virtualcam_variables,
};

#[cfg(test)]
mod tests {
    use super::*;
    use forge_registry::TriggerKindDescriptor;
    use serde_json::json;

    fn matches_kind(kind: &str) -> bool {
        VIRTUALCAM_STATUS_CHANGED.matches_trigger(
            &TriggerConfig::new(),
            &Event::new(EventSource::Obs, kind, json!({})),
        )
    }

    #[test]
    fn matches_virtualcam_kind() {
        assert!(matches_kind("obs.virtualcam.started"));
    }

    #[test]
    fn rejects_non_virtualcam_kind() {
        assert!(!matches_kind("obs.streaming.started"));
    }
}
