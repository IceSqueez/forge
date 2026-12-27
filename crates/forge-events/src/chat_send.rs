use forge_types::EventId;
use serde::{Deserialize, Serialize};

use crate::{EventSeverity, TypedEvent};

pub const SENT_AS_FIELD: &str = "sent_as";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenderRole {
    Streamer,
    Bot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActingSender {
    pub role: SenderRole,
    pub login: String,
}

impl ActingSender {
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_into(&self, payload: &mut serde_json::Value) {
        if let (Some(fields), Ok(sent_as)) = (payload.as_object_mut(), serde_json::to_value(self)) {
            fields.insert(SENT_AS_FIELD.to_owned(), sent_as);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSendRequest {
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whisper_to_login: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(default, skip_serializing_if = "SendOrigin::is_automation")]
    pub origin: SendOrigin,
}

impl TypedEvent for ChatSendRequest {
    const KIND: &'static str = "chat.send.request";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSendAttempt {
    pub channel: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_as: Option<SenderRole>,
    #[serde(default, skip_serializing_if = "SendOrigin::is_automation")]
    pub origin: SendOrigin,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendOrigin {
    Operator,
    #[default]
    Automation,
}

impl SendOrigin {
    fn is_automation(&self) -> bool {
        *self == Self::Automation
    }
}

impl TypedEvent for ChatSendAttempt {
    const KIND: &'static str = "chat.send.attempt";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrelatedChatSendAttempt {
    #[serde(flatten)]
    pub attempt: ChatSendAttempt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcomes_caused_by: Option<EventId>,
}

impl TypedEvent for CorrelatedChatSendAttempt {
    const KIND: &'static str = ChatSendAttempt::KIND;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSent {
    pub channel: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_as: Option<ActingSender>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

impl TypedEvent for ChatSent {
    const KIND: &'static str = "chat.send";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSendFailed {
    pub channel: String,
    pub error: String,
    #[serde(default)]
    pub delivery: FailedDelivery,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailedDelivery {
    NotDelivered,
    #[default]
    Unconfirmed,
}

impl TypedEvent for ChatSendFailed {
    const KIND: &'static str = "chat.send.failed";

    fn severity(&self) -> EventSeverity {
        EventSeverity::Failure
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhisperSent {
    pub channel: String,
    pub whisper_to_login: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_as: Option<ActingSender>,
}

impl TypedEvent for WhisperSent {
    const KIND: &'static str = "chat.whisper.sent";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EventSource;

    fn attempt() -> ChatSendAttempt {
        ChatSendAttempt {
            channel: "kick".to_owned(),
            message: "!scene ending".to_owned(),
            sent_as: Some(SenderRole::Bot),
            origin: SendOrigin::Automation,
        }
    }

    mod chat_send_attempt {
        use super::*;

        #[test]
        fn automation_origin_is_left_off_wire() {
            let wire = serde_json::to_value(attempt()).unwrap();

            assert_eq!(wire.get("origin"), None);
        }

        #[test]
        fn wire_without_origin_reads_back_as_automation() {
            let mut wire = serde_json::to_value(attempt()).unwrap();
            wire.as_object_mut().unwrap().remove("origin");

            let back: ChatSendAttempt = serde_json::from_value(wire).unwrap();

            assert_eq!(back.origin, SendOrigin::Automation);
        }

        #[test]
        fn operator_origin_is_named_on_wire() {
            let operator = ChatSendAttempt {
                origin: SendOrigin::Operator,
                ..attempt()
            };

            let wire = serde_json::to_value(&operator).unwrap();

            assert_eq!(wire["origin"].as_str(), Some("operator"));
        }

        #[test]
        fn operator_attempt_reads_back_unchanged() {
            let operator = ChatSendAttempt {
                origin: SendOrigin::Operator,
                ..attempt()
            };
            let wire = serde_json::to_value(&operator).unwrap();

            let back: ChatSendAttempt = serde_json::from_value(wire).unwrap();

            assert_eq!(back, operator);
        }
    }

    mod correlated_chat_send_attempt {
        use super::*;

        #[test]
        fn decodes_as_plain_attempt() {
            let request = EventId::new();
            let correlated = CorrelatedChatSendAttempt {
                attempt: attempt(),
                outcomes_caused_by: Some(request),
            }
            .into_event(EventSource::Kick, Some(request));

            assert_eq!(ChatSendAttempt::from_event(&correlated), Some(attempt()));
        }

        #[test]
        fn plain_attempt_decodes_as_uncorrelated() {
            let plain = attempt().into_event(EventSource::Kick, None);

            assert_eq!(
                CorrelatedChatSendAttempt::from_event(&plain),
                Some(CorrelatedChatSendAttempt {
                    attempt: attempt(),
                    outcomes_caused_by: None,
                })
            );
        }
    }
}
