use super::event_kinds;

pub const CHAT_MESSAGE_SENT: &str = event_kinds::CHAT_MESSAGE_SENT;
pub const CHAT_COMMAND: &str = "kick.chat.command";
pub const CHAT_MESSAGE_DELETED: &str = event_kinds::CHAT_MESSAGE_DELETED;
pub const MODERATION_BANNED: &str = event_kinds::MODERATION_BANNED;
pub(crate) const CHANNEL_SUBSCRIBED: &str = event_kinds::CHANNEL_SUBSCRIBED;
pub(crate) const CHANNEL_SUBSCRIPTION_GIFTS: &str = event_kinds::CHANNEL_SUBSCRIPTION_GIFTS;
pub(crate) const CHANNEL_HOSTED: &str = event_kinds::CHANNEL_HOSTED;
pub(crate) const CHANNEL_REWARD_REDEMPTION_UPDATED: &str =
    event_kinds::CHANNEL_REWARD_REDEMPTION_UPDATED;
pub(crate) const LIVESTREAM_STATUS_UPDATED: &str = event_kinds::LIVESTREAM_STATUS_UPDATED;
pub(crate) const LIVESTREAM_METADATA_UPDATED: &str = event_kinds::LIVESTREAM_METADATA_UPDATED;
