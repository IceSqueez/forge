use super::families;
use forge_events::Event;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};
use forge_types::TriggerConfig;

use crate::vocabulary::{event_kinds, messages, trigger_ids};

fn matches(_config: &TriggerConfig, event: &Event) -> bool {
    matches!(
        event.kind.as_str(),
        event_kinds::RECORDING_STARTING
            | event_kinds::RECORDING_STARTED
            | event_kinds::RECORDING_STOPPING
            | event_kinds::RECORDING_STOPPED
            | event_kinds::RECORDING_PAUSED
            | event_kinds::RECORDING_RESUMED
    )
}

pub(crate) const RECORD_STATUS_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::RECORDING_STATUS_CHANGED,
    source: EventSource::Obs,
    label: "OBS recording status changed",
    summary: "Fires on any recording output state transition (starting, started, stopping, stopped, paused, resumed).",
    search_text: "obs recording status changed any transition lifecycle",
    icon: "record",
    prefix: event_kinds::RECORDING_PREFIX,
    matcher: TriggerMatcher::Custom(matches),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_RECORDING_STATUS_CHANGE),
    config_fields: no_config_fields,
    variables: families::record_variables,
};

#[cfg(test)]
mod tests {
    use super::*;
    use forge_registry::TriggerKindDescriptor;
    use serde_json::json;

    fn matches_kind(kind: &str) -> bool {
        RECORD_STATUS_CHANGED.matches_trigger(
            &TriggerConfig::new(),
            &Event::new(EventSource::Obs, kind, json!({})),
        )
    }

    #[test]
    fn matches_only_lifecycle_kinds() {
        let matched: Vec<&str> = [
            "obs.recording.starting",
            "obs.recording.started",
            "obs.recording.stopping",
            "obs.recording.stopped",
            "obs.recording.paused",
            "obs.recording.resumed",
            "obs.recording.file_changed",
            "obs.scene.changed",
        ]
        .into_iter()
        .filter(|kind| matches_kind(kind))
        .collect();

        assert_eq!(
            matched,
            [
                "obs.recording.starting",
                "obs.recording.started",
                "obs.recording.stopping",
                "obs.recording.stopped",
                "obs.recording.paused",
                "obs.recording.resumed",
            ]
        );
    }
}
