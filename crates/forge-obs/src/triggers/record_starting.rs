use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const RECORD_STARTING: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::RECORDING_STARTING,
    source: EventSource::Obs,
    label: "OBS recording starting",
    summary: "Fires when OBS begins the recording start sequence (before output is active).",
    search_text: "obs recording starting begin capture",
    icon: "record",
    prefix: event_kinds::RECORDING_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::RECORDING_STARTING),
    condition: TriggerCondition::Fixed(messages::CONDITION_RECORDING_STARTING),
    config_fields: no_config_fields,
    variables: families::record_variables,
};
