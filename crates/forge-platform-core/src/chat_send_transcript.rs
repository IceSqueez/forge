use forge_events::{
    ChatSendAttempt, ChatSendFailed, ChatSent, CorrelatedChatSendAttempt, Event, EventSource,
    SendOrigin, SenderRole, TypedEvent, WhisperSent,
};
use forge_types::EventId;

use crate::chat_send_outcome::ChatSendOutcome;

#[derive(Debug, Clone, PartialEq, Eq)]
enum SendShape {
    Message,
    Reply { parent_message_id: String },
    Whisper { recipient_login: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSendTranscript {
    source: EventSource,
    channel: String,
    message: String,
    shape: SendShape,
}

impl ChatSendTranscript {
    pub fn message(
        source: EventSource,
        channel: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::shaped(source, channel, message, SendShape::Message)
    }

    pub fn reply(
        source: EventSource,
        channel: impl Into<String>,
        message: impl Into<String>,
        parent_message_id: impl Into<String>,
    ) -> Self {
        let shape = SendShape::Reply {
            parent_message_id: parent_message_id.into(),
        };
        Self::shaped(source, channel, message, shape)
    }

    pub fn whisper(
        source: EventSource,
        channel: impl Into<String>,
        message: impl Into<String>,
        recipient_login: impl Into<String>,
    ) -> Self {
        let shape = SendShape::Whisper {
            recipient_login: recipient_login.into(),
        };
        Self::shaped(source, channel, message, shape)
    }

    fn shaped(
        source: EventSource,
        channel: impl Into<String>,
        message: impl Into<String>,
        shape: SendShape,
    ) -> Self {
        Self {
            source,
            channel: channel.into(),
            message: message.into(),
            shape,
        }
    }

    pub fn attempt(
        &self,
        origin: SendOrigin,
        sent_as: Option<SenderRole>,
        caused_by: EventId,
    ) -> Option<Event> {
        self.posts_to_chat().then(|| {
            self.attempt_payload(origin, sent_as)
                .into_event(self.source, Some(caused_by))
        })
    }

    pub fn correlated_attempt(
        &self,
        origin: SendOrigin,
        sent_as: Option<SenderRole>,
        outcomes_caused_by: EventId,
    ) -> Option<Event> {
        self.posts_to_chat().then(|| {
            CorrelatedChatSendAttempt {
                attempt: self.attempt_payload(origin, sent_as),
                outcomes_caused_by: Some(outcomes_caused_by),
            }
            .into_event(self.source, Some(outcomes_caused_by))
        })
    }

    pub fn outcome(&self, outcome: &ChatSendOutcome, caused_by: EventId) -> Event {
        let caused_by = Some(caused_by);
        match (outcome, &self.shape) {
            (Ok(sent), SendShape::Whisper { recipient_login }) => WhisperSent {
                channel: self.channel.clone(),
                whisper_to_login: recipient_login.clone(),
                sent_as: sent.sent_as.clone(),
            }
            .into_event(self.source, caused_by),
            (Ok(sent), SendShape::Message | SendShape::Reply { .. }) => ChatSent {
                channel: self.channel.clone(),
                message: self.message.clone(),
                reply_to_message_id: self.reply_parent(),
                sent_as: sent.sent_as.clone(),
                message_id: sent.message_id.clone(),
            }
            .into_event(self.source, caused_by),
            (Err(failure), _) => ChatSendFailed {
                channel: self.channel.clone(),
                error: failure.to_string(),
                delivery: failure.delivery(),
            }
            .into_event(self.source, caused_by),
        }
    }

    fn attempt_payload(&self, origin: SendOrigin, sent_as: Option<SenderRole>) -> ChatSendAttempt {
        ChatSendAttempt {
            channel: self.channel.clone(),
            message: self.message.clone(),
            sent_as,
            origin,
        }
    }

    fn posts_to_chat(&self) -> bool {
        !matches!(self.shape, SendShape::Whisper { .. })
    }

    fn reply_parent(&self) -> Option<String> {
        match &self.shape {
            SendShape::Reply { parent_message_id } => Some(parent_message_id.clone()),
            SendShape::Message | SendShape::Whisper { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_events::{ActingSender, FailedDelivery};
    use rstest::rstest;
    use serde::de::DeserializeOwned;

    use super::*;
    use crate::PlatformError;
    use crate::chat::SentChat;
    use crate::chat_send_outcome::ChatSendFailure;

    const SOURCE: EventSource = EventSource::Kick;
    const CHANNEL: &str = "streamer_channel";
    const MESSAGE: &str = "hello chat";
    const PARENT_ID: &str = "parent-message-1";
    const RECIPIENT: &str = "viewer_login";

    fn message() -> ChatSendTranscript {
        ChatSendTranscript::message(SOURCE, CHANNEL, MESSAGE)
    }

    fn reply() -> ChatSendTranscript {
        ChatSendTranscript::reply(SOURCE, CHANNEL, MESSAGE, PARENT_ID)
    }

    fn whisper() -> ChatSendTranscript {
        ChatSendTranscript::whisper(SOURCE, CHANNEL, MESSAGE, RECIPIENT)
    }

    fn bot() -> ActingSender {
        ActingSender {
            role: SenderRole::Bot,
            login: "forge_bot".into(),
        }
    }

    fn delivered() -> ChatSendOutcome {
        Ok(SentChat {
            sent_as: Some(bot()),
            message_id: Some("sent-message-7".into()),
        })
    }

    fn cause() -> PlatformError {
        PlatformError::Refused {
            reason: "message is a duplicate".into(),
        }
    }

    fn payload<T: TypedEvent + DeserializeOwned>(event: &Event) -> T {
        assert_eq!(event.kind, T::KIND);
        serde_json::from_value(event.payload.clone()).unwrap()
    }

    mod attempt {
        use super::*;

        #[rstest]
        #[case::message(message())]
        #[case::reply(reply())]
        fn describes_chat_post_caused_by_request(#[case] transcript: ChatSendTranscript) {
            let caused_by = EventId::new();

            let event = transcript
                .attempt(
                    SendOrigin::Automation,
                    Some(SenderRole::Streamer),
                    caused_by,
                )
                .unwrap();

            assert_eq!((event.source, event.caused_by), (SOURCE, Some(caused_by)));
            assert_eq!(
                payload::<ChatSendAttempt>(&event),
                ChatSendAttempt {
                    channel: CHANNEL.into(),
                    message: MESSAGE.into(),
                    sent_as: Some(SenderRole::Streamer),
                    origin: SendOrigin::Automation,
                },
            );
        }

        #[test]
        fn is_none_for_whisper() {
            assert!(
                whisper()
                    .attempt(SendOrigin::Automation, None, EventId::new())
                    .is_none()
            );
        }
    }

    mod correlated_attempt {
        use super::*;

        #[test]
        fn names_outcome_cause_on_both_links() {
            let outcomes_caused_by = EventId::new();

            let event = reply()
                .correlated_attempt(
                    SendOrigin::Automation,
                    Some(SenderRole::Bot),
                    outcomes_caused_by,
                )
                .unwrap();

            assert_eq!(event.caused_by, Some(outcomes_caused_by));
            assert_eq!(
                payload::<CorrelatedChatSendAttempt>(&event),
                CorrelatedChatSendAttempt {
                    attempt: ChatSendAttempt {
                        channel: CHANNEL.into(),
                        message: MESSAGE.into(),
                        sent_as: Some(SenderRole::Bot),
                        origin: SendOrigin::Automation,
                    },
                    outcomes_caused_by: Some(outcomes_caused_by),
                },
            );
        }

        #[test]
        fn is_none_for_whisper() {
            assert!(
                whisper()
                    .correlated_attempt(SendOrigin::Automation, None, EventId::new())
                    .is_none()
            );
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn delivered_message_becomes_chat_sent_without_reply_parent() {
            let caused_by = EventId::new();

            let event = message().outcome(&delivered(), caused_by);

            assert_eq!((event.source, event.caused_by), (SOURCE, Some(caused_by)));
            assert_eq!(
                payload::<ChatSent>(&event),
                ChatSent {
                    channel: CHANNEL.into(),
                    message: MESSAGE.into(),
                    reply_to_message_id: None,
                    sent_as: Some(bot()),
                    message_id: Some("sent-message-7".into()),
                },
            );
        }

        #[test]
        fn delivered_reply_becomes_chat_sent_naming_its_parent() {
            let event = reply().outcome(&delivered(), EventId::new());

            assert_eq!(
                payload::<ChatSent>(&event).reply_to_message_id.as_deref(),
                Some(PARENT_ID),
            );
        }

        #[test]
        fn delivered_whisper_becomes_whisper_sent_to_recipient() {
            let caused_by = EventId::new();

            let event = whisper().outcome(&delivered(), caused_by);

            assert_eq!(event.caused_by, Some(caused_by));
            assert_eq!(
                payload::<WhisperSent>(&event),
                WhisperSent {
                    channel: CHANNEL.into(),
                    whisper_to_login: RECIPIENT.into(),
                    sent_as: Some(bot()),
                },
            );
        }

        #[rstest]
        #[case::message(message())]
        #[case::reply(reply())]
        #[case::whisper(whisper())]
        fn failed_send_becomes_send_failed_carrying_cause_text(
            #[case] transcript: ChatSendTranscript,
        ) {
            let caused_by = EventId::new();
            let outcome: ChatSendOutcome = Err(ChatSendFailure::unconfirmed(cause()));

            let event = transcript.outcome(&outcome, caused_by);

            assert_eq!(event.caused_by, Some(caused_by));
            assert_eq!(
                payload::<ChatSendFailed>(&event),
                ChatSendFailed {
                    channel: CHANNEL.into(),
                    error: cause().to_string(),
                    delivery: FailedDelivery::Unconfirmed,
                },
            );
        }
    }
}
