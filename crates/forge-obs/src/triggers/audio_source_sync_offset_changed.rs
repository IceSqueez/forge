use super::audio_source;
use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
};
use forge_types::SynthesisHint;

use crate::vocabulary::fields::audio as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const SYNC_OFFSET_MIN_MS: i64 = -950;
const SYNC_OFFSET_MAX_MS: i64 = 20_000;

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::source::NAME, fields::SOURCE_NAME),
    EventVariable::int(variables::source::SYNC_OFFSET_MS, fields::SYNC_OFFSET_MS).synthesis(
        SynthesisHint::BoundedInt {
            min: SYNC_OFFSET_MIN_MS,
            max: SYNC_OFFSET_MAX_MS,
        },
    ),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const AUDIO_SOURCE_SYNC_OFFSET_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::AUDIO_SOURCE_SYNC_OFFSET_CHANGED,
    source: EventSource::Obs,
    label: "OBS audio source sync offset changed",
    summary: "Fires when the audio sync offset of an OBS input source changes.",
    search_text: "obs audio sync offset delay source input milliseconds",
    icon: "timer",
    prefix: event_kinds::AUDIO_PREFIX,
    matcher: TriggerMatcher::KindWhere(
        event_kinds::AUDIO_SOURCE_SYNC_OFFSET_CHANGED,
        audio_source::source_name_matches,
    ),
    condition: TriggerCondition::FromConfig(audio_source::condition_display),
    config_fields: audio_source::config_fields,
    variables,
};
