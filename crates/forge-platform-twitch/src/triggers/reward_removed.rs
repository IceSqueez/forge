use super::families;
use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_POINTS_REWARD_REMOVED,
    category: TriggerCategory::ChannelPoints,
    label: "Channel point reward removed",
    summary: "Fires when a channel point reward is deleted from the broadcaster's channel",
    search_text: "twitch channel points reward removed deleted",
    icon: "star",
    kind: event_kinds::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_REMOVE,
    variables: families::reward_variables,
    ..TwitchTriggerSpec::BASE
};
