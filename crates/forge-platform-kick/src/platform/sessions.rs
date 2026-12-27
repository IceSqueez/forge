use forge_types::RecoverMutex;
use std::sync::{Arc, Mutex, MutexGuard};

use forge_events::{
    ChatReceiveHealth, ChatReceiveHealthChanged, ConnectionState, Event, EventPublisher,
    EventSource, TypedEvent,
};
use forge_platform_core::{ConnectionTransition, connection_state_changed_event};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::pusher::chat::{ChatLinkFailure, ChatLinkStatus, KickChatHandle};
use forge_events::EventChannel;

pub(crate) const PLATFORM_ID: &str = crate::vocabulary::INTEGRATION_ID;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SessionGeneration(u64);

impl SessionGeneration {
    fn successor(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

struct LiveSession {
    cancel: CancellationToken,
    handle: Option<KickChatHandle>,
}

impl LiveSession {
    async fn stop(self) {
        self.cancel.cancel();
        if let Some(handle) = self.handle {
            handle.stop().await;
        }
    }
}

struct SessionSlot {
    live: SessionGeneration,
    session: Option<LiveSession>,
}

impl SessionSlot {
    fn retire(&mut self) -> (SessionGeneration, Option<LiveSession>) {
        self.live = self.live.successor();
        (self.live, self.session.take())
    }

    fn is_live(&self, generation: SessionGeneration) -> bool {
        self.live == generation
    }
}

#[derive(Clone)]
struct SessionOutlet {
    slot: Arc<Mutex<SessionSlot>>,
    events: Arc<EventChannel>,
    state_tx: watch::Sender<ConnectionState>,
    failure: Arc<Mutex<Option<ChatLinkFailure>>>,
    receive: Arc<Mutex<ChatReceiveHealth>>,
}

impl SessionOutlet {
    fn lock(&self) -> MutexGuard<'_, SessionSlot> {
        self.slot.lock_recover()
    }

    fn announce(&self, status: ChatLinkStatus) {
        *self.failure.lock_recover() = status.failure;
        self.events.publish(connection_state_changed_event(
            PLATFORM_ID,
            status.state,
            status.transition,
        ));
        self.state_tx.send_replace(status.state);
    }

    fn record_receive(&self, health: ChatReceiveHealth, event: Event) {
        *self.receive.lock_recover() = health;
        self.events.publish(event);
    }

    fn settle_receive_unhealthy(&self) {
        let mut receive = self.receive.lock_recover();
        if *receive == ChatReceiveHealth::Unhealthy {
            return;
        }
        *receive = ChatReceiveHealth::Unhealthy;
        self.events.publish(
            ChatReceiveHealthChanged {
                health: ChatReceiveHealth::Unhealthy,
            }
            .into_event(EventSource::Kick, None),
        );
    }
}

pub(crate) struct SessionTicket {
    generation: SessionGeneration,
    cancel: CancellationToken,
}

impl SessionTicket {
    pub(crate) fn cancellation(&self) -> CancellationToken {
        self.cancel.clone()
    }
}

#[derive(Clone)]
pub(crate) struct SessionPublisher {
    outlet: SessionOutlet,
    generation: SessionGeneration,
}

impl SessionPublisher {
    pub(crate) fn publish_event(&self, event: Event) -> bool {
        let slot = self.outlet.lock();
        if !slot.is_live(self.generation) {
            return false;
        }
        self.outlet.events.publish(event);
        true
    }

    pub(crate) fn publish_receive_health(&self, health: ChatReceiveHealth, event: Event) -> bool {
        let slot = self.outlet.lock();
        if !slot.is_live(self.generation) {
            return false;
        }
        self.outlet.record_receive(health, event);
        true
    }

    pub(crate) fn publish_status(&self, status: ChatLinkStatus) -> bool {
        let slot = self.outlet.lock();
        if !slot.is_live(self.generation) {
            return false;
        }
        self.outlet.announce(status);
        true
    }
}

pub(crate) struct ChatSessions {
    outlet: SessionOutlet,
}

impl ChatSessions {
    pub(crate) fn new(events: Arc<EventChannel>) -> Self {
        let (state_tx, _) = watch::channel(ConnectionState::Disconnected);
        Self {
            outlet: SessionOutlet {
                slot: Arc::new(Mutex::new(SessionSlot {
                    live: SessionGeneration(0),
                    session: None,
                })),
                events,
                state_tx,
                failure: Arc::new(Mutex::new(None)),
                receive: Arc::new(Mutex::new(ChatReceiveHealth::Unhealthy)),
            },
        }
    }

    pub(crate) fn failure(&self) -> Option<ChatLinkFailure> {
        *self.outlet.failure.lock_recover()
    }

    pub(crate) fn state_receiver(&self) -> watch::Receiver<ConnectionState> {
        self.outlet.state_tx.subscribe()
    }

    pub(crate) fn connection_state(&self) -> ConnectionState {
        match &self.outlet.lock().session {
            Some(LiveSession {
                handle: Some(handle),
                ..
            }) => handle.connection_state(),
            Some(LiveSession { handle: None, .. }) => ConnectionState::Connecting,
            None => *self.outlet.state_tx.borrow(),
        }
    }

    pub(crate) async fn begin(&self) -> SessionTicket {
        let cancel = CancellationToken::new();
        let (generation, previous) = {
            let mut slot = self.outlet.lock();
            let retired = slot.retire();
            slot.session = Some(LiveSession {
                cancel: cancel.clone(),
                handle: None,
            });
            *self.outlet.failure.lock_recover() = None;
            retired
        };
        if let Some(previous) = previous {
            previous.stop().await;
        }
        self.outlet.settle_receive_unhealthy();
        SessionTicket { generation, cancel }
    }

    pub(crate) fn publisher(&self, ticket: &SessionTicket) -> SessionPublisher {
        SessionPublisher {
            outlet: self.outlet.clone(),
            generation: ticket.generation,
        }
    }

    pub(crate) async fn install(&self, ticket: SessionTicket, handle: KickChatHandle) {
        let superseded = {
            let mut slot = self.outlet.lock();
            if slot.is_live(ticket.generation)
                && let Some(session) = slot.session.as_mut()
            {
                session.handle = Some(handle);
                None
            } else {
                Some(handle)
            }
        };
        if let Some(handle) = superseded {
            handle.stop().await;
        }
    }

    pub(crate) fn abandon(&self, ticket: &SessionTicket) {
        let mut slot = self.outlet.lock();
        if !slot.is_live(ticket.generation) {
            return;
        }
        slot.session = None;
        self.settle_disconnected(ConnectionTransition::Unexpected);
    }

    pub(crate) fn abandon_failed(&self, ticket: &SessionTicket, failure: ChatLinkFailure) {
        let mut slot = self.outlet.lock();
        if !slot.is_live(ticket.generation) {
            return;
        }
        slot.session = None;
        self.outlet.announce(ChatLinkStatus::failed(failure));
    }

    pub(crate) async fn end(&self) {
        let (generation, previous) = self.outlet.lock().retire();
        if let Some(previous) = previous {
            previous.stop().await;
        }
        let slot = self.outlet.lock();
        if slot.is_live(generation) {
            self.outlet.settle_receive_unhealthy();
            self.settle_disconnected(ConnectionTransition::Expected);
        }
    }

    fn settle_disconnected(&self, transition: ConnectionTransition) {
        if *self.outlet.state_tx.borrow() == ConnectionState::Disconnected {
            return;
        }
        self.outlet.announce(ChatLinkStatus {
            state: ConnectionState::Disconnected,
            transition,
            failure: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use forge_events::{EventChannel, EventSource, EventSubscription};
    use forge_events::{PlatformConnectionChanged, TypedEvent};
    use futures::FutureExt;
    use rstest::rstest;

    use super::*;
    use crate::pusher::chat::tests::handle_reporting;

    fn sessions() -> (ChatSessions, EventSubscription) {
        let events = Arc::new(EventChannel::new(crate::platform::EVENT_CHANNEL_CAPACITY));
        let stream = events.subscribe();
        (ChatSessions::new(events), stream)
    }

    fn status(state: ConnectionState) -> ChatLinkStatus {
        ChatLinkStatus {
            state,
            transition: ConnectionTransition::Unexpected,
            failure: None,
        }
    }

    fn chat_event() -> Event {
        Event::new(
            EventSource::Kick,
            "kick.chat.message.sent",
            serde_json::Value::Null,
        )
    }

    fn drain(stream: &mut EventSubscription) -> Vec<Event> {
        let mut published = Vec::new();
        while let Some(Ok(event)) = stream.recv().now_or_never() {
            published.push(event);
        }
        published
    }

    fn link_announcements(stream: &mut EventSubscription) -> Vec<(String, Option<bool>)> {
        drain(stream)
            .into_iter()
            .filter(|event| event.kind == PlatformConnectionChanged::KIND)
            .map(|event| {
                (
                    event.payload["state"].as_str().unwrap().to_owned(),
                    event.payload["expected"].as_bool(),
                )
            })
            .collect()
    }

    #[derive(Debug, Clone, Copy)]
    enum Retirement {
        NewerBegin,
        End,
    }

    mod retired_session {
        use super::*;

        #[rstest]
        #[case::newer_begin(Retirement::NewerBegin)]
        #[case::end(Retirement::End)]
        #[tokio::test]
        async fn publishes_nothing(#[case] retirement: Retirement) {
            let (sessions, mut stream) = sessions();
            let retired = sessions.publisher(&sessions.begin().await);
            match retirement {
                Retirement::NewerBegin => drop(sessions.begin().await),
                Retirement::End => sessions.end().await,
            }

            let accepted = (
                retired.publish_event(chat_event()),
                retired.publish_status(status(ConnectionState::Connected)),
            );

            assert_eq!(
                (
                    accepted,
                    drain(&mut stream).len(),
                    *sessions.state_receiver().borrow()
                ),
                ((false, false), 0, ConnectionState::Disconnected)
            );
        }
    }

    mod live_session {
        use super::*;

        #[tokio::test]
        async fn forwards_event_with_status() {
            let (sessions, mut stream) = sessions();
            let live = sessions.publisher(&sessions.begin().await);
            let event = chat_event();
            let event_id = event.id;

            let accepted = (
                live.publish_event(event),
                live.publish_status(status(ConnectionState::Connected)),
            );

            let published: Vec<_> = drain(&mut stream).into_iter().map(|e| e.id).collect();
            assert_eq!(
                (
                    accepted,
                    published.first().copied(),
                    published.len(),
                    *sessions.state_receiver().borrow()
                ),
                ((true, true), Some(event_id), 2, ConnectionState::Connected)
            );
        }
    }

    mod install {
        use super::*;

        #[tokio::test]
        async fn stops_superseded_handle() {
            let (sessions, _stream) = sessions();
            let superseded = sessions.begin().await;
            drop(sessions.begin().await);
            let handle_cancel = CancellationToken::new();
            let mut handle = handle_reporting(ConnectionState::Connected, handle_cancel.clone());
            let joined = Arc::new(AtomicBool::new(false));
            let joined_flag = Arc::clone(&joined);
            handle.attach(async move {
                handle_cancel.cancelled().await;
                joined_flag.store(true, Ordering::SeqCst);
            });

            sessions.install(superseded, handle).await;

            assert_eq!(
                (joined.load(Ordering::SeqCst), sessions.connection_state()),
                (true, ConnectionState::Connecting)
            );
        }
    }

    mod abandon {
        use super::*;

        #[tokio::test]
        async fn keeps_newer_session() {
            let (sessions, mut stream) = sessions();
            let superseded = sessions.begin().await;
            drop(sessions.begin().await);

            sessions.abandon(&superseded);

            assert_eq!(
                (sessions.connection_state(), drain(&mut stream).len()),
                (ConnectionState::Connecting, 0)
            );
        }

        #[tokio::test]
        async fn settles_disconnected_unexpected_after_live_link() {
            let (sessions, mut stream) = sessions();
            let previous = sessions.publisher(&sessions.begin().await);
            previous.publish_status(status(ConnectionState::Connected));
            let failing = sessions.begin().await;
            drain(&mut stream);

            sessions.abandon(&failing);

            assert_eq!(
                (link_announcements(&mut stream), sessions.connection_state()),
                (
                    vec![("disconnected".to_owned(), Some(false))],
                    ConnectionState::Disconnected
                )
            );
        }
    }

    mod end {
        use super::*;

        #[tokio::test]
        async fn announces_disconnected_expected_once_when_repeated() {
            let (sessions, mut stream) = sessions();
            let live = sessions.publisher(&sessions.begin().await);
            live.publish_status(status(ConnectionState::Connected));
            drain(&mut stream);

            sessions.end().await;
            sessions.end().await;

            assert_eq!(
                link_announcements(&mut stream),
                vec![("disconnected".to_owned(), Some(true))]
            );
        }
    }

    mod abandon_failed {
        use super::*;

        #[tokio::test]
        async fn ignores_superseded_settings_failure() {
            let (sessions, _stream) = sessions();
            let superseded = sessions.begin().await;
            drop(sessions.begin().await);

            sessions.abandon_failed(&superseded, ChatLinkFailure::SettingsUnavailable);

            assert_eq!(
                (sessions.failure(), sessions.connection_state()),
                (None, ConnectionState::Connecting)
            );
        }
    }

    mod failure {
        use super::*;

        #[tokio::test]
        async fn lasts_until_next_begin() {
            let (sessions, _stream) = sessions();
            let failing = sessions.begin().await;
            sessions.abandon_failed(&failing, ChatLinkFailure::SettingsRejected);
            let recorded = sessions.failure();

            drop(sessions.begin().await);

            assert_eq!(
                (recorded, sessions.failure()),
                (Some(ChatLinkFailure::SettingsRejected), None)
            );
        }
    }
}
