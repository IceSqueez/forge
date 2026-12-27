use super::families;
use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_POINTS_REWARD_UPDATED,
    category: TriggerCategory::ChannelPoints,
    label: "Channel point reward updated",
    summary: "Fires when an existing channel point reward is modified on the broadcaster's channel",
    search_text: "twitch channel points reward updated changed modified",
    icon: "star",
    kind: event_kinds::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_UPDATE,
    variables: families::reward_variables,
    ..TwitchTriggerSpec::BASE
};
