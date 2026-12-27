pub mod automod;
pub mod channel;
pub mod chat;
pub(crate) mod engagement;
pub mod moderation;
pub mod parties;
pub mod rewards;
pub mod support;

use forge_events::{EventSeverity, TypedEvent};
use forge_types::PlatformId;
use serde::{Deserialize, Serialize};

use super::event_kinds;
use crate::bot_account::{BotModerator, BotStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PlatformReauthRequired {
    pub platform_id: PlatformId,
}

impl TypedEvent for PlatformReauthRequired {
    const KIND: &'static str = event_kinds::PLATFORM_REAUTH_REQUIRED;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BotStatusTag {
    NotConnected,
    Connected,
    ReauthRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BotStatusChanged {
    pub(crate) status: BotStatusTag,
    pub(crate) login: Option<String>,
    pub(crate) moderator: BotModerator,
}

impl BotStatusChanged {
    pub(crate) fn new(status: &BotStatus, moderator: BotModerator) -> Self {
        let tag = match status {
            BotStatus::NotConnected => BotStatusTag::NotConnected,
            BotStatus::Connected { .. } => BotStatusTag::Connected,
            BotStatus::ReauthRequired { .. } => BotStatusTag::ReauthRequired,
        };
        Self {
            status: tag,
            login: status.login().map(str::to_owned),
            moderator,
        }
    }
}

impl TypedEvent for BotStatusChanged {
    const KIND: &'static str = event_kinds::BOT_STATUS_CHANGED;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackLevel {
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderFallback {
    pub level: FallbackLevel,
    pub operation: String,
    pub reason: String,
}

impl TypedEvent for SenderFallback {
    const KIND: &'static str = event_kinds::SENDER_FALLBACK;

    fn severity(&self) -> EventSeverity {
        match self.level {
            FallbackLevel::Warning => EventSeverity::Warning,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct EventSubSubscriptionCreated {
    #[serde(rename = "type")]
    pub subscription_type: String,
    pub(crate) subscription_id: Option<String>,
    pub condition: serde_json::Value,
}

impl TypedEvent for EventSubSubscriptionCreated {
    const KIND: &'static str = event_kinds::EVENTSUB_SUBSCRIPTION_CREATED;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use rstest::rstest;

    mod bot_status {
        use super::*;

        fn wire(status: &BotStatus, moderator: BotModerator) -> serde_json::Value {
            serde_json::to_value(BotStatusChanged::new(status, moderator)).unwrap()
        }

        #[rstest]
        #[case::not_connected(BotStatus::NotConnected, "not_connected", json!(null))]
        #[case::connected(BotStatus::Connected { login: "forgebot".to_owned() }, "connected", json!("forgebot"))]
        #[case::reauth_required(BotStatus::ReauthRequired { login: "forgebot".to_owned() }, "reauth_required", json!("forgebot"))]
        fn payload_carries_wire_status_with_login(
            #[case] status: BotStatus,
            #[case] wire_status: &str,
            #[case] wire_login: serde_json::Value,
        ) {
            assert_eq!(
                wire(&status, BotModerator::Unknown),
                json!({"status": wire_status, "login": wire_login, "moderator": "unknown"})
            );
        }

        #[rstest]
        #[case::unknown(BotModerator::Unknown, "unknown")]
        #[case::moderator(BotModerator::Moderator, "moderator")]
        #[case::not_moderator(BotModerator::NotModerator, "not_moderator")]
        fn payload_carries_wire_moderator(
            #[case] moderator: BotModerator,
            #[case] wire_moderator: &str,
        ) {
            assert_eq!(
                wire(&BotStatus::NotConnected, moderator)["moderator"],
                json!(wire_moderator)
            );
        }
    }

    mod sender_fallback {
        use forge_events::{Event, EventSource};

        use super::*;

        #[rstest]
        #[case::empty_payload(json!({}))]
        #[case::missing_reason(json!({"level": "warning", "operation": "chat.send"}))]
        #[case::unknown_level(json!({"level": "fatal", "operation": "chat.send", "reason": "x"}))]
        fn decode_rejects_malformed_payload(#[case] payload: serde_json::Value) {
            let event = Event::new(EventSource::Twitch, SenderFallback::KIND, payload);

            assert_eq!(SenderFallback::from_event(&event), None);
        }
    }

    #[test]
    fn subscription_created_payload_renames_type_key_keeping_null_id() {
        let payload = serde_json::to_value(EventSubSubscriptionCreated {
            subscription_type: "stream.online".to_owned(),
            subscription_id: None,
            condition: json!({"broadcaster_user_id": "B"}),
        })
        .unwrap();

        assert_eq!(
            payload,
            json!({
                "type": "stream.online",
                "subscription_id": null,
                "condition": {"broadcaster_user_id": "B"},
            })
        );
    }
}
