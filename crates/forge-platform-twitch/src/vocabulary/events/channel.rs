use forge_events::TypedEvent;
use serde::{Deserialize, Serialize};

use super::parties::{TwitchBroadcaster, TwitchUser};
use crate::vocabulary::event_kinds;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StreamWentOnline {
    pub stream: LiveStream,
    pub broadcaster: TwitchBroadcaster,
}

impl TypedEvent for StreamWentOnline {
    const KIND: &'static str = event_kinds::STREAM_ONLINE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LiveStream {
    pub id: String,
    #[serde(rename = "type")]
    pub(crate) stream_type: String,
    pub started_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StreamWentOffline {
    pub broadcaster: TwitchBroadcaster,
}

impl TypedEvent for StreamWentOffline {
    const KIND: &'static str = event_kinds::STREAM_OFFLINE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChannelUpdated {
    pub channel: ChannelInfo,
}

impl TypedEvent for ChannelUpdated {
    const KIND: &'static str = event_kinds::CHANNEL_UPDATE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelInfo {
    pub title: String,
    pub language: String,
    pub category_id: String,
    pub category_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AdBreakBegan {
    pub ad_break: AdBreak,
    pub requester: TwitchUser,
}

impl TypedEvent for AdBreakBegan {
    const KIND: &'static str = event_kinds::CHANNEL_AD_BREAK_BEGIN;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AdBreak {
    pub duration_seconds: i64,
    pub(crate) is_automatic: bool,
    pub started_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ShoutoutSent {
    pub(crate) to_broadcaster: TwitchUser,
    pub viewer_count: i64,
    pub started_at: String,
}

impl TypedEvent for ShoutoutSent {
    const KIND: &'static str = event_kinds::CHANNEL_SHOUTOUT_CREATE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ShoutoutReceived {
    pub(crate) from_broadcaster: TwitchUser,
    pub viewer_count: i64,
    pub started_at: String,
}

impl TypedEvent for ShoutoutReceived {
    const KIND: &'static str = event_kinds::CHANNEL_SHOUTOUT_RECEIVE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarSessionBegan {
    pub session: GuestStarSessionOpening,
}

impl TypedEvent for GuestStarSessionBegan {
    const KIND: &'static str = event_kinds::CHANNEL_GUEST_STAR_SESSION_BEGIN;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarSessionOpening {
    pub id: String,
    pub started_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarSessionEnded {
    pub session: GuestStarSessionSpan,
}

impl TypedEvent for GuestStarSessionEnded {
    const KIND: &'static str = event_kinds::CHANNEL_GUEST_STAR_SESSION_END;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarSessionSpan {
    pub id: String,
    pub started_at: String,
    pub ended_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarSettingsUpdated {
    pub settings: GuestStarSettings,
}

impl TypedEvent for GuestStarSettingsUpdated {
    const KIND: &'static str = event_kinds::CHANNEL_GUEST_STAR_SETTINGS_UPDATE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarSettings {
    pub(crate) slot_count: i64,
    pub(crate) group_layout: String,
    pub(crate) is_moderator_send_live_enabled: bool,
    pub(crate) is_browser_source_audio_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarGuestUpdated {
    pub session_id: String,
    pub(crate) slot_id: String,
    pub state: String,
    pub(crate) guest: GuestStarGuest,
    pub host: GuestStarHost,
}

impl TypedEvent for GuestStarGuestUpdated {
    const KIND: &'static str = event_kinds::CHANNEL_GUEST_STAR_GUEST_UPDATE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarGuest {
    pub id: Option<String>,
    pub login: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GuestStarHost {
    pub(crate) video_enabled: bool,
    pub(crate) audio_enabled: bool,
    pub volume: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UserUpdated {
    pub user: UpdatedUser,
}

impl TypedEvent for UserUpdated {
    const KIND: &'static str = event_kinds::USER_UPDATE;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UpdatedUser {
    pub id: String,
    pub login: String,
    pub display_name: String,
    pub description: String,
}
