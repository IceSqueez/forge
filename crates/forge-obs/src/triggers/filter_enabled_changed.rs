use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const FILTER_ENABLED_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::FILTER_ENABLED_CHANGED,
    source: EventSource::Obs,
    label: "OBS filter enable state changed",
    summary: "Fires when a filter on an OBS source is enabled or disabled.",
    search_text: "obs filter enabled disabled toggled source",
    icon: "filter",
    prefix: event_kinds::FILTER_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::FILTER_ENABLED_CHANGED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_FILTER_ENABLE_STATE_CHANGED),
    config_fields: no_config_fields,
    variables: families::filter_enabled_changed_variables,
};
