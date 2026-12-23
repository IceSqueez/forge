use forge_events::TypedEvent;
use serde::{Deserialize, Serialize};

use super::parties::{TwitchBroadcaster, TwitchUser};
use crate::vocabulary::event_kinds;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatMessageReceived {
    pub channel: String,
    pub user: ChatAuthor,
    pub message: String,
    pub badges: Vec<String>,
    pub color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cheer: Option<ChatCheer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) from_channel: Option<ChatOrigin>,
}

impl TypedEvent for ChatMessageReceived {
    const KIND: &'static str = event_kinds::CHANNEL_CHAT_MESSAGE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAuthor {
    pub login: String,
    pub id: String,
    pub display_name: String,
    pub roles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatCheer {
    pub bits: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatOrigin {
    pub login: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatMessageDeleted {
    pub message_id: String,
    pub target_user: TwitchUser,
}

impl TypedEvent for ChatMessageDeleted {
    const KIND: &'static str = event_kinds::CHANNEL_CHAT_MESSAGE_DELETE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatCleared {
    pub broadcaster: TwitchBroadcaster,
}

impl TypedEvent for ChatCleared {
    const KIND: &'static str = event_kinds::CHANNEL_CHAT_CLEAR;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatSettingsUpdated {
    pub settings: ChatSettings,
}

impl TypedEvent for ChatSettingsUpdated {
    const KIND: &'static str = event_kinds::CHANNEL_CHAT_SETTINGS_UPDATE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatSettings {
    pub(crate) emote_mode: bool,
    pub(crate) follower_mode: bool,
    pub(crate) follower_mode_duration_minutes: Option<i64>,
    pub(crate) slow_mode: bool,
    pub(crate) slow_mode_wait_time_seconds: Option<i64>,
    pub(crate) subscriber_mode: bool,
    pub(crate) unique_chat_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SharedChatState {
    pub(crate) shared_chat: SharedChatSession,
    pub host: TwitchUser,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SharedChatSession {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct SharedChatBegan(pub SharedChatState);

impl TypedEvent for SharedChatBegan {
    const KIND: &'static str = event_kinds::CHANNEL_SHARED_CHAT_BEGIN;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct SharedChatUpdated(pub SharedChatState);

impl TypedEvent for SharedChatUpdated {
    const KIND: &'static str = event_kinds::CHANNEL_SHARED_CHAT_UPDATE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct SharedChatEnded(pub SharedChatState);

impl TypedEvent for SharedChatEnded {
    const KIND: &'static str = event_kinds::CHANNEL_SHARED_CHAT_END;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WhisperReceived {
    pub user: WhisperSender,
    pub whisper: WhisperBody,
    pub(crate) whisper_thread_id: String,
}

impl TypedEvent for WhisperReceived {
    const KIND: &'static str = event_kinds::USER_WHISPER_MESSAGE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WhisperSender {
    pub id: String,
    pub login: String,
    pub display_name: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WhisperBody {
    pub text: String,
}
