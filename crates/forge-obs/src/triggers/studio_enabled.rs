use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::{event_kinds, messages, trigger_ids};

pub(crate) const STUDIO_ENABLED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::STUDIO_ENABLED,
    source: EventSource::Obs,
    label: "OBS Studio Mode enabled",
    summary: "Fires when OBS Studio Mode is turned on.",
    search_text: "obs studio mode enabled on preview program",
    icon: "layout-columns",
    prefix: event_kinds::STUDIO_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::STUDIO_ENABLED),
    condition: TriggerCondition::Fixed(messages::CONDITION_STUDIO_MODE_ENABLED),
    config_fields: no_config_fields,
    variables: families::studio_variables,
};
