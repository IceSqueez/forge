use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const FILTER_REMOVED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::FILTER_REMOVED,
    source: EventSource::Obs,
    label: "OBS filter removed",
    summary: "Fires when a filter is removed from an OBS source.",
    search_text: "obs filter removed deleted source",
    icon: "filter-x",
    prefix: event_kinds::FILTER_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::FILTER_REMOVED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_FILTER_REMOVED),
    config_fields: no_config_fields,
    variables: families::filter_source_variables,
};
