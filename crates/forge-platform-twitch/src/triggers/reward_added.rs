use super::families;
use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_POINTS_REWARD_ADDED,
    category: TriggerCategory::ChannelPoints,
    label: "Channel point reward added",
    summary: "Fires when a new channel point reward is created on the broadcaster's channel",
    search_text: "twitch channel points reward created added new",
    icon: "star",
    kind: event_kinds::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_ADD,
    variables: families::reward_variables,
    ..TwitchTriggerSpec::BASE
};
