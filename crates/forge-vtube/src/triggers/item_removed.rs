use super::families;
use forge_events::EventSource;
use forge_registry::{EventTriggerSpec, TriggerCondition, TriggerMatcher, no_config_fields};

use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) const ITEM_REMOVED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::ITEM_REMOVED,
    source: EventSource::VTube,
    label: "VTube Studio item removed",
    summary: "Fires when an item is removed from the VTube Studio scene.",
    search_text: "vtube item removed unloaded prop sticker",
    icon: "image-off",
    prefix: event_kinds::ITEM_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::ITEM_REMOVED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_ITEM),
    config_fields: no_config_fields,
    variables: families::item_variables,
};
