use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const FILTER_CREATED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::FILTER_CREATED,
    source: EventSource::Obs,
    label: "OBS filter created",
    summary: "Fires when a filter is added to an OBS source.",
    search_text: "obs filter created added source",
    icon: "filter",
    prefix: event_kinds::FILTER_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::FILTER_CREATED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_FILTER_CREATED),
    config_fields: no_config_fields,
    variables: families::filter_created_variables,
};
