use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const STREAM_STARTING: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::STREAMING_STARTING,
    source: EventSource::Obs,
    label: "OBS stream starting",
    summary: "Fires when OBS begins the stream start sequence (before output is active).",
    search_text: "obs stream starting go live begin",
    icon: "broadcast",
    prefix: event_kinds::STREAMING_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::STREAMING_STARTING),
    condition: TriggerCondition::Fixed(messages::CONDITION_STREAM_STARTING),
    config_fields: no_config_fields,
    variables: families::stream_variables,
};
