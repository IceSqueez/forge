use std::sync::atomic::{AtomicU8, Ordering};

use async_trait::async_trait;
use forge_events::{
    ActingSender, ConnectionState, Event, EventSource, EventSubscription,
    PlatformConnectionChanged, TypedEvent,
};

use crate::PlatformError;
use crate::chat_send_outcome::{ChatSendFailure, ChatSendOutcome};
use crate::collections::{CollectionRevisionSignal, CollectionRevisions};
use crate::sender::SenderPreference;

fn encode_state(state: ConnectionState) -> u8 {
    match state {
        ConnectionState::Disconnected => 0,
        ConnectionState::Connecting => 1,
        ConnectionState::Connected => 2,
        ConnectionState::Reconnecting => 3,
    }
}

fn decode_state(value: u8) -> ConnectionState {
    match value {
        1 => ConnectionState::Connecting,
        2 => ConnectionState::Connected,
        3 => ConnectionState::Reconnecting,
        _ => ConnectionState::Disconnected,
    }
}

pub struct AtomicConnectionState {
    state: AtomicU8,
    status_changes: CollectionRevisionSignal,
}

impl AtomicConnectionState {
    pub fn new(initial: ConnectionState) -> Self {
        Self {
            state: AtomicU8::new(encode_state(initial)),
            status_changes: CollectionRevisionSignal::new(),
        }
    }

    pub fn load(&self) -> ConnectionState {
        decode_state(self.state.load(Ordering::Relaxed))
    }

    pub fn store(&self, state: ConnectionState) {
        let previous = self.state.swap(encode_state(state), Ordering::Relaxed);
        if decode_state(previous) != state {
            self.status_changes.bump();
        }
    }

    pub fn status_revisions(&self) -> CollectionRevisions {
        self.status_changes.subscribe()
    }

    pub fn mark_status_changed(&self) {
        self.status_changes.bump();
    }

    pub fn advance(
        &self,
        platform_id: &str,
        next: ConnectionState,
        transition: ConnectionTransition,
    ) -> Option<Event> {
        let previous = self.load();
        self.store(next);
        (previous != next).then(|| connection_state_changed_event(platform_id, next, transition))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SentChat {
    pub sent_as: Option<ActingSender>,
    pub message_id: Option<String>,
}

#[async_trait]
pub trait ChatPlatform: Send + Sync {
    fn connection_state(&self) -> ConnectionState;
    async fn connect(&self) -> Result<(), PlatformError>;
    async fn disconnect(&self) -> Result<(), PlatformError>;
    async fn send_message(&self, channel: &str, text: &str) -> ChatSendOutcome;

    async fn send_reply(
        &self,
        channel: &str,
        _reply_parent_message_id: &str,
        text: &str,
    ) -> ChatSendOutcome {
        self.send_message(channel, text).await
    }

    async fn send_whisper(&self, _recipient_login: &str, _text: &str) -> ChatSendOutcome {
        Err(ChatSendFailure::before_hand_off(
            PlatformError::Unsupported {
                feature: WHISPER_FEATURE.to_owned(),
            },
        ))
    }

    async fn send_message_as(
        &self,
        channel: &str,
        text: &str,
        sender: SenderPreference,
    ) -> ChatSendOutcome {
        warn_if_bot_sender_ignored(sender, channel);
        self.send_message(channel, text).await
    }

    async fn send_reply_as(
        &self,
        channel: &str,
        reply_parent_message_id: &str,
        text: &str,
        sender: SenderPreference,
    ) -> ChatSendOutcome {
        warn_if_bot_sender_ignored(sender, channel);
        self.send_reply(channel, reply_parent_message_id, text)
            .await
    }

    async fn send_whisper_as(
        &self,
        recipient_login: &str,
        text: &str,
        _sender: SenderPreference,
    ) -> ChatSendOutcome {
        self.send_whisper(recipient_login, text).await
    }

    fn events(&self) -> EventSubscription;
}

const WHISPER_FEATURE: &str = "chat.whisper";
const BOT_SENDER_IGNORED_CODE: &str = "chat.bot_sender_ignored";

fn warn_if_bot_sender_ignored(sender: SenderPreference, channel: &str) {
    if sender == SenderPreference::BotOnly {
        tracing::warn!(
            code = BOT_SENDER_IGNORED_CODE,
            channel,
            sender = sender.as_str(),
            "bot sender is not supported here; posting as the streamer"
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionTransition {
    Expected,
    Unexpected,
}

impl ConnectionTransition {
    pub fn is_expected(self) -> bool {
        matches!(self, Self::Expected)
    }
}

pub fn connection_state_changed_event(
    platform_id: &str,
    state: ConnectionState,
    transition: ConnectionTransition,
) -> Event {
    PlatformConnectionChanged {
        platform_id: platform_id.to_owned(),
        state,
        expected: transition.is_expected(),
    }
    .into_event(EventSource::Core, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_change_moves_the_status_revision_and_repeating_the_state_does_not() {
        let state = AtomicConnectionState::new(ConnectionState::Connecting);
        let mut revisions = state.status_revisions();

        state.store(ConnectionState::Connecting);
        assert!(!revisions.moved(), "stored the same state");

        state.store(ConnectionState::Connected);
        assert!(revisions.moved(), "stored a new state");

        let repeated = state.advance(
            "obs",
            ConnectionState::Connected,
            ConnectionTransition::Unexpected,
        );
        assert!(repeated.is_none());
        assert!(!revisions.moved(), "advanced to the same state");

        let moved = state.advance(
            "obs",
            ConnectionState::Reconnecting,
            ConnectionTransition::Unexpected,
        );
        assert!(moved.is_some());
        assert!(revisions.moved(), "advanced to a new state");
    }

    #[test]
    fn connection_state_serde_format_is_lowercase_for_each_variant() {
        for (state, expected) in [
            (ConnectionState::Disconnected, "disconnected"),
            (ConnectionState::Connecting, "connecting"),
            (ConnectionState::Connected, "connected"),
            (ConnectionState::Reconnecting, "reconnecting"),
        ] {
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(json, format!("\"{expected}\""));
            let back: ConnectionState = serde_json::from_str(&json).unwrap();
            assert_eq!(back, state);
        }
    }

    struct PlainOnlyPlatform {
        sent: std::sync::Mutex<Vec<(String, String)>>,
    }

    impl PlainOnlyPlatform {
        fn new() -> Self {
            Self {
                sent: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn sent(&self) -> Vec<(String, String)> {
            self.sent.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl ChatPlatform for PlainOnlyPlatform {
        fn connection_state(&self) -> ConnectionState {
            ConnectionState::Connected
        }
        async fn connect(&self) -> Result<(), PlatformError> {
            Ok(())
        }
        async fn disconnect(&self) -> Result<(), PlatformError> {
            Ok(())
        }
        async fn send_message(&self, channel: &str, text: &str) -> ChatSendOutcome {
            self.sent
                .lock()
                .unwrap()
                .push((channel.to_owned(), text.to_owned()));
            Ok(SentChat::default())
        }
        fn events(&self) -> EventSubscription {
            forge_events::EventChannel::new(1).subscribe()
        }
    }

    #[tokio::test]
    async fn send_reply_without_override_falls_back_to_a_plain_message_on_the_same_channel() {
        let platform = PlainOnlyPlatform::new();

        platform.send_reply("chan", "msg-1", "hello").await.unwrap();

        assert_eq!(
            platform.sent(),
            vec![("chan".to_owned(), "hello".to_owned())]
        );
    }

    #[tokio::test]
    async fn send_whisper_without_override_is_unsupported_and_never_posts_to_public_chat() {
        let platform = PlainOnlyPlatform::new();

        let err = platform.send_whisper("viewer", "secret").await.unwrap_err();

        assert!(
            matches!(err.cause(), PlatformError::Unsupported { feature } if feature == "chat.whisper"),
            "got {err:?}"
        );
        assert_eq!(err.delivery(), forge_events::FailedDelivery::NotDelivered);
        assert!(platform.sent().is_empty(), "whisper leaked to public chat");
    }

    #[tokio::test]
    async fn every_preference_sends_through_the_existing_methods_and_reports_no_acting_sender() {
        for sender in SenderPreference::ALL {
            let platform = PlainOnlyPlatform::new();

            let message = platform.send_message_as("chan", "one", sender).await;
            let reply = platform.send_reply_as("chan", "msg-1", "two", sender).await;

            assert_eq!(message.unwrap(), SentChat::default(), "{sender:?}");
            assert_eq!(reply.unwrap(), SentChat::default(), "{sender:?}");
            assert_eq!(
                platform.sent(),
                vec![
                    ("chan".to_owned(), "one".to_owned()),
                    ("chan".to_owned(), "two".to_owned()),
                ],
                "{sender:?}"
            );
        }
    }

    #[tokio::test]
    async fn every_preference_whisper_surfaces_the_existing_whisper_outcome() {
        for sender in SenderPreference::ALL {
            let platform = PlainOnlyPlatform::new();

            let err = platform
                .send_whisper_as("viewer", "secret", sender)
                .await
                .unwrap_err();

            assert!(
                matches!(err.cause(), PlatformError::Unsupported { feature } if feature == "chat.whisper"),
                "{sender:?} got {err:?}"
            );
        }
    }
}
