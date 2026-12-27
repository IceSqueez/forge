use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const TRANSITION_STARTED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::TRANSITION_STARTED,
    source: EventSource::Obs,
    label: "OBS scene transition started",
    summary: "Fires when a scene transition begins in OBS.",
    search_text: "obs scene transition started begin fade cut stinger",
    icon: "arrow-right",
    prefix: event_kinds::TRANSITION_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::TRANSITION_STARTED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_TRANSITION_STARTED),
    config_fields: no_config_fields,
    variables: families::transition_variables,
};
