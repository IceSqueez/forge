use super::audio_source;
use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
};

use crate::vocabulary::fields::audio as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::source::NAME, fields::SOURCE_NAME),
    EventVariable::float(variables::source::VOLUME_DB, fields::VOLUME_DB),
    EventVariable::float(
        variables::source::VOLUME_MULTIPLIER,
        fields::VOLUME_MULTIPLIER,
    ),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const AUDIO_SOURCE_VOLUME_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::AUDIO_SOURCE_VOLUME_CHANGED,
    source: EventSource::Obs,
    label: "OBS audio source volume changed",
    summary: "Fires when the volume level of an OBS input source changes.",
    search_text: "obs audio volume db decibel source input level",
    icon: "volume",
    prefix: event_kinds::AUDIO_PREFIX,
    matcher: TriggerMatcher::KindWhere(
        event_kinds::AUDIO_SOURCE_VOLUME_CHANGED,
        audio_source::source_name_matches,
    ),
    condition: TriggerCondition::FromConfig(audio_source::condition_display),
    config_fields: audio_source::config_fields,
    variables,
};
