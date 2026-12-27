use super::audio_source;
use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher};

use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const AUDIO_SOURCE_MUTE_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::AUDIO_SOURCE_MUTE_CHANGED,
    source: EventSource::Obs,
    label: "OBS audio source mute changed",
    summary: "Fires when an OBS input source is muted or unmuted.",
    search_text: "obs audio mute unmute source input microphone",
    icon: "microphone-off",
    prefix: event_kinds::AUDIO_PREFIX,
    matcher: TriggerMatcher::KindWhere(
        event_kinds::AUDIO_SOURCE_MUTE_CHANGED,
        audio_source::source_name_matches,
    ),
    condition: TriggerCondition::FromConfig(audio_source::condition_display),
    config_fields: audio_source::config_fields,
    variables: families::source_mute_variables,
};
