use forge_events::{
    ChatSendAttempt, ChatSendFailed, ChatSent, CorrelatedChatSendAttempt, Event, EventSource,
    SenderRole, TypedEvent, WhisperSent,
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

    pub fn attempt(&self, sent_as: Option<SenderRole>, caused_by: EventId) -> Option<Event> {
        self.posts_to_chat().then(|| {
            self.attempt_payload(sent_as)
                .into_event(self.source, Some(caused_by))
        })
    }

    pub fn correlated_attempt(
        &self,
        sent_as: Option<SenderRole>,
        outcomes_caused_by: EventId,
    ) -> Option<Event> {
        self.posts_to_chat().then(|| {
            CorrelatedChatSendAttempt {
                attempt: self.attempt_payload(sent_as),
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

    fn attempt_payload(&self, sent_as: Option<SenderRole>) -> ChatSendAttempt {
        ChatSendAttempt {
            channel: self.channel.clone(),
            message: self.message.clone(),
            sent_as,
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
