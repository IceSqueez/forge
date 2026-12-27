mod sessions;

use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{
    ChatReceiveHealthChanged, ConnectionState, Event, EventChannel, EventSubscription, TypedEvent,
};
use forge_platform_core::{ChatPlatform, ChatSendOutcome, PlatformEndpoints, PlatformError};
use forge_storage::BanLedgerRepo;
use tokio::sync::{mpsc, watch};

use crate::ban_ledger::observed_ban;

use crate::api::chat_messages::KickSendChat;
use crate::api::chat_sender::{ChatLine, KickChatSender};
use crate::auth::credentials_manager::KickCredentialsManager;
use crate::platform::sessions::{ChatSessions, PLATFORM_ID, SessionPublisher};
use crate::pusher::chat::{ChatLinkFailure, ChatLinkStatus, KickChat, PusherTiming};
use crate::pusher::chatroom_lookup::ChannelInfoFetcher;
use crate::pusher::error::KickError;
use crate::pusher::realtime_settings::PusherSettingsSource;
use crate::vocabulary::{event_kinds, messages};

const CHAT_FORWARD_CAPACITY: usize = 256;
pub(crate) const EVENT_CHANNEL_CAPACITY: usize = forge_events::PLATFORM_EVENT_CHANNEL_CAPACITY;

pub struct KickPlatform {
    events: Arc<EventChannel>,
    credentials_manager: Arc<KickCredentialsManager>,
    endpoints: PlatformEndpoints,
    channel_info: Arc<ChannelInfoFetcher>,
    realtime: Arc<PusherSettingsSource>,
    sender: KickChatSender,
    ban_ledger: Arc<dyn BanLedgerRepo>,
    sessions: ChatSessions,
    pusher_timing: PusherTiming,
}

impl KickPlatform {
    pub fn new(
        endpoints: &PlatformEndpoints,
        credentials_manager: Arc<KickCredentialsManager>,
        sender: Arc<KickSendChat>,
        channel_info: Arc<ChannelInfoFetcher>,
        realtime: Arc<PusherSettingsSource>,
        ban_ledger: Arc<dyn BanLedgerRepo>,
        pusher_timing: PusherTiming,
    ) -> Self {
        let events = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let sender = credentialed_sender(sender, &credentials_manager);
        Self {
            sessions: ChatSessions::new(Arc::clone(&events)),
            events,
            credentials_manager,
            endpoints: endpoints.clone(),
            channel_info,
            realtime,
            sender,
            ban_ledger,
            pusher_timing,
        }
    }

    pub(crate) fn state_receiver(&self) -> watch::Receiver<ConnectionState> {
        self.sessions.state_receiver()
    }

    pub(crate) fn connect_failure(&self) -> Option<forge_types::MessageRef> {
        self.sessions.failure().map(|failure| match failure {
            ChatLinkFailure::SettingsUnavailable => messages::chat_settings_unavailable(),
            ChatLinkFailure::SettingsRejected => messages::chat_settings_rejected(),
        })
    }

    pub(crate) fn ban_ledger(&self) -> &Arc<dyn BanLedgerRepo> {
        &self.ban_ledger
    }
}

fn credentialed_sender(
    client: Arc<KickSendChat>,
    credentials_manager: &Arc<KickCredentialsManager>,
) -> KickChatSender {
    let token_manager = Arc::clone(credentials_manager);
    let identity_manager = Arc::clone(credentials_manager);
    KickChatSender::new(
        client,
        Arc::new(move || {
            let manager = Arc::clone(&token_manager);
            Box::pin(async move { manager.get_valid_access_token().await })
        }),
        Arc::new(move || {
            let manager = Arc::clone(&identity_manager);
            Box::pin(async move { manager.user_id().await })
        }),
    )
}

struct ObservedBanRecorder {
    ban_ledger: Arc<dyn BanLedgerRepo>,
    broadcaster_user_id: u64,
}

impl ObservedBanRecorder {
    async fn record(&self, event: &Event) {
        let Some(entry) = observed_ban(&event.payload, self.broadcaster_user_id, event.timestamp)
        else {
            return;
        };
        if let Err(error) = self.ban_ledger.upsert(&entry, event.timestamp).await {
            tracing::warn!(%error, "observed kick ban not recorded in the ban ledger");
        }
    }
}

async fn forward_chat_events(
    mut chat_rx: mpsc::Receiver<Event>,
    recorder: ObservedBanRecorder,
    publisher: SessionPublisher,
) {
    while let Some(event) = chat_rx.recv().await {
        if event.kind == event_kinds::MODERATION_BANNED {
            recorder.record(&event).await;
        }
        let published = match ChatReceiveHealthChanged::from_event(&event) {
            Some(change) => publisher.publish_receive_health(change.health, event),
            None => publisher.publish_event(event),
        };
        if !published {
            break;
        }
    }
}

async fn forward_link_status(
    mut state_rx: watch::Receiver<ChatLinkStatus>,
    publisher: SessionPublisher,
) {
    loop {
        let status = *state_rx.borrow_and_update();
        if !publisher.publish_status(status) || state_rx.changed().await.is_err() {
            break;
        }
    }
}

#[async_trait]
impl ChatPlatform for KickPlatform {
    fn connection_state(&self) -> ConnectionState {
        self.sessions.connection_state()
    }

    async fn connect(&self) -> Result<(), PlatformError> {
        let creds = self.credentials_manager.load().await?.ok_or_else(|| {
            PlatformError::ReauthRequired {
                platform: PLATFORM_ID.to_owned(),
            }
        })?;

        let ticket = self.sessions.begin().await;
        let (chat_tx, chat_rx) = mpsc::channel::<Event>(CHAT_FORWARD_CAPACITY);
        let connected = KickChat::new(
            &self.endpoints,
            creds.username,
            creds.user_id,
            Arc::clone(&self.channel_info),
            Arc::clone(&self.realtime),
            self.pusher_timing,
        )
        .connect_until(chat_tx, ticket.cancellation())
        .await;
        let mut handle = match connected {
            Ok(handle) => handle,
            Err(KickError::ConnectCancelled) => return Ok(()),
            Err(KickError::RealtimeSettingsUnavailable) => {
                self.sessions
                    .abandon_failed(&ticket, ChatLinkFailure::SettingsUnavailable);
                return Err(map_connect_error(KickError::RealtimeSettingsUnavailable));
            }
            Err(err) => {
                self.sessions.abandon(&ticket);
                return Err(map_connect_error(err));
            }
        };

        let publisher = self.sessions.publisher(&ticket);
        handle.attach(forward_chat_events(
            chat_rx,
            ObservedBanRecorder {
                ban_ledger: Arc::clone(&self.ban_ledger),
                broadcaster_user_id: creds.user_id,
            },
            publisher.clone(),
        ));
        handle.attach(forward_link_status(handle.state_receiver(), publisher));

        self.sessions.install(ticket, handle).await;
        Ok(())
    }

    async fn disconnect(&self) -> Result<(), PlatformError> {
        self.sessions.end().await;
        Ok(())
    }

    async fn send_message(&self, _channel: &str, text: &str) -> ChatSendOutcome {
        self.sender
            .send(text, ChatLine::Message { as_bot: false })
            .await
            .map_err(|undelivered| undelivered.failure)
    }

    async fn send_reply(
        &self,
        _channel: &str,
        reply_parent_message_id: &str,
        text: &str,
    ) -> ChatSendOutcome {
        self.sender
            .send(
                text,
                ChatLine::Reply {
                    parent_message_id: reply_parent_message_id,
                },
            )
            .await
            .map_err(|undelivered| undelivered.failure)
    }

    fn events(&self) -> EventSubscription {
        self.events.subscribe()
    }
}

fn map_connect_error(err: KickError) -> PlatformError {
    match err {
        KickError::Http { status, body } => PlatformError::Http { status, body },
        KickError::Network { reason }
        | KickError::WebSocket { reason }
        | KickError::ChannelInfoUnavailable { reason, .. } => PlatformError::Network { reason },
        KickError::EndpointDrift { reason } => PlatformError::MalformedResponse { reason },
        KickError::ChatroomIdNotFound { slug } => PlatformError::Network {
            reason: format!("chatroom_id missing for '{slug}'"),
        },
        KickError::ChannelIdNotFound { .. }
        | KickError::ConnectCancelled
        | KickError::RealtimeSettingsUnavailable => PlatformError::Network {
            reason: err.to_string(),
        },
    }
}

#[cfg(test)]
pub(crate) mod tests {
    mod receive_health;

    use rstest::rstest;

    use forge_storage::test_support::MemoryCredentials;
    use forge_types::OAuthToken;

    use std::sync::Mutex as StdMutex;
    use std::time::Duration as StdDuration;

    use forge_events::{PlatformConnectionChanged, TypedEvent};
    use forge_storage::StorageError;
    use time::{Duration, OffsetDateTime};

    use super::*;
    use crate::auth::credentials::{KICK_CREDENTIAL_ID, KickCredentials};
    use crate::pusher::chatroom_lookup::ChannelInfoFetcher;

    fn repo_with_valid_creds() -> Arc<MemoryCredentials> {
        let creds = KickCredentials {
            access_token: OAuthToken::new("tok"),
            refresh_token: OAuthToken::new("ref"),
            user_id: 42,
            username: "streamer".to_owned(),
            client_id: "cid".to_owned(),
            expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
        };
        Arc::new(MemoryCredentials::holding(
            KICK_CREDENTIAL_ID,
            &serde_json::to_string(&creds).unwrap(),
        ))
    }

    fn platform(repo: Arc<MemoryCredentials>, api: forge_net::Gateway) -> KickPlatform {
        let manager = Arc::new(crate::test_support::offline_manager(repo));
        KickPlatform::new(
            &crate::test_support::unreachable_endpoints(),
            manager,
            Arc::new(KickSendChat::new(api)),
            crate::test_support::unreachable_channel_info(),
            crate::test_support::offline_realtime(),
            crate::test_support::MemoryBanLedger::shared(),
            PusherTiming::default(),
        )
    }

    async fn step_delivery(server: &wiremock::MockServer) -> Option<forge_events::FailedDelivery> {
        use forge_registry::{RunContext, SubActionRunner};

        let runner = crate::sub_actions::SendMessageRunner::new(
            Arc::new(KickSendChat::new(crate::test_support::api_at(
                &server.uri(),
            ))),
            crate::test_support::token_source(),
            crate::test_support::broadcaster_id_source(42),
        );
        let config = std::collections::BTreeMap::from([(
            "message".to_owned(),
            forge_types::Variant::String("hello".to_owned()),
        )]);
        let stack = forge_types::ArgStack::new();
        let publisher = crate::test_support::CapturingPublisher::default();

        runner
            .execute(
                &config,
                &RunContext::leaf(&stack, 0, forge_types::EventId::new(), &publisher),
            )
            .await;

        let events = publisher.events();
        assert!(
            events
                .iter()
                .any(|event| event.kind == forge_events::ChatSent::KIND
                    || event.kind == forge_events::ChatSendFailed::KIND),
            "the step published no send outcome"
        );
        events
            .iter()
            .find_map(forge_events::ChatSendFailed::from_event)
            .map(|failed| failed.delivery)
    }

    const BANNED_STEP_DEADLINE: StdDuration = StdDuration::from_secs(30);

    #[derive(Default)]
    struct GatedBanLedger {
        upserts: StdMutex<Vec<forge_storage::BanLedgerEntry>>,
        entered: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }

    #[async_trait]
    impl BanLedgerRepo for GatedBanLedger {
        async fn upsert(
            &self,
            entry: &forge_storage::BanLedgerEntry,
            _now: OffsetDateTime,
        ) -> Result<forge_storage::BanLedgerEntry, StorageError> {
            self.upserts.lock().unwrap().push(entry.clone());
            self.entered.notify_one();
            self.release.notified().await;
            Ok(entry.clone())
        }

        async fn remove(&self, _key: &forge_storage::BanLedgerKey) -> Result<bool, StorageError> {
            Ok(false)
        }

        async fn get(
            &self,
            _key: &forge_storage::BanLedgerKey,
            _now: OffsetDateTime,
        ) -> Result<Option<forge_storage::BanLedgerEntry>, StorageError> {
            Ok(None)
        }

        async fn list_active(
            &self,
            _platform: forge_types::PlatformId,
            _channel_id: &str,
            _now: OffsetDateTime,
            _limit: usize,
        ) -> Result<Vec<forge_storage::BanLedgerEntry>, StorageError> {
            Ok(Vec::new())
        }
    }

    fn user_banned_frame(duration_secs: Option<u64>) -> String {
        let mut inner = serde_json::json!({
            "user": { "id": 77, "username": "Troll" },
            "banned_by": { "id": 2, "username": "ModAlice" },
            "permanent_ban_reason": ""
        });
        if let Some(seconds) = duration_secs {
            inner["duration"] = serde_json::json!(seconds);
        }
        serde_json::json!({
            "event": "App\\Events\\UserBannedEvent",
            "channel": "chatrooms.4242.v2",
            "data": inner.to_string()
        })
        .to_string()
    }

    fn subscription_ack() -> String {
        serde_json::json!({
            "event": crate::pusher::protocol::SUBSCRIPTION_SUCCEEDED,
            "channel": "chatrooms.4242.v2",
            "data": "{}"
        })
        .to_string()
    }

    async fn pusher_peer_sending(frame: String) -> String {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(message)) = ws.next().await {
                if matches!(message, Message::Text(_)) {
                    break;
                }
            }
            ws.send(Message::Text(subscription_ack().into()))
                .await
                .unwrap();
            ws.send(Message::Text(frame.into())).await.unwrap();
            while let Some(Ok(_)) = ws.next().await {}
        });
        format!("ws://{socket_addr}/app")
    }

    pub(crate) async fn platform_on_chat(
        frame: String,
        ledger: Arc<dyn BanLedgerRepo>,
    ) -> (KickPlatform, wiremock::MockServer) {
        let socket_base = pusher_peer_sending(frame).await;
        platform_on_socket(socket_base, ledger).await
    }

    async fn platform_on_socket(
        socket_base: String,
        ledger: Arc<dyn BanLedgerRepo>,
    ) -> (KickPlatform, wiremock::MockServer) {
        platform_on_socket_timed(socket_base, ledger, PusherTiming::default()).await
    }

    async fn platform_on_socket_timed(
        socket_base: String,
        ledger: Arc<dyn BanLedgerRepo>,
        timing: PusherTiming,
    ) -> (KickPlatform, wiremock::MockServer) {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v2/channels/streamer"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                    "id": 77,
                    "chatroom": { "id": 4242 },
                    "livestream": null
                })),
            )
            .mount(&server)
            .await;
        let platform = platform_on_timed(
            socket_base,
            format!("{}/api/v2", server.uri()),
            ledger,
            timing,
        );
        (platform, server)
    }

    fn endpoints_on(socket_base: String, channel_api_base: String) -> PlatformEndpoints {
        let overrides = [
            (
                crate::endpoint_surfaces::KICK_CHANNEL_API.env_var(),
                channel_api_base,
            ),
            (
                crate::endpoint_surfaces::KICK_CHAT_SOCKET.env_var(),
                socket_base,
            ),
        ];
        PlatformEndpoints::resolve(crate::endpoint_surfaces::ENDPOINT_SURFACES, |variable| {
            overrides
                .iter()
                .find(|(name, _)| *name == variable)
                .map(|(_, base)| std::ffi::OsString::from(base))
        })
        .unwrap()
    }

    fn platform_on(
        socket_base: String,
        channel_api_base: String,
        ledger: Arc<dyn BanLedgerRepo>,
    ) -> KickPlatform {
        platform_on_timed(
            socket_base,
            channel_api_base,
            ledger,
            PusherTiming::default(),
        )
    }

    fn platform_on_timed(
        socket_base: String,
        channel_api_base: String,
        ledger: Arc<dyn BanLedgerRepo>,
        timing: PusherTiming,
    ) -> KickPlatform {
        let endpoints = endpoints_on(socket_base, channel_api_base);
        let channel_info = ChannelInfoFetcher::new(
            crate::gateway::kick_channel_info_gateway(
                &endpoints,
                crate::test_support::granting_limiter(),
                Arc::new(crate::test_support::CapturingPublisher::default()),
            )
            .unwrap(),
        );
        platform_sharing_timed(
            &endpoints,
            Arc::new(channel_info),
            crate::test_support::offline_realtime_with_stored_settings(),
            ledger,
            timing,
        )
    }

    fn platform_sharing(
        endpoints: &PlatformEndpoints,
        channel_info: Arc<ChannelInfoFetcher>,
        realtime: Arc<PusherSettingsSource>,
        ledger: Arc<dyn BanLedgerRepo>,
    ) -> KickPlatform {
        platform_sharing_timed(
            endpoints,
            channel_info,
            realtime,
            ledger,
            PusherTiming::default(),
        )
    }

    fn platform_sharing_timed(
        endpoints: &PlatformEndpoints,
        channel_info: Arc<ChannelInfoFetcher>,
        realtime: Arc<PusherSettingsSource>,
        ledger: Arc<dyn BanLedgerRepo>,
        timing: PusherTiming,
    ) -> KickPlatform {
        let manager = Arc::new(KickCredentialsManager::new(
            repo_with_valid_creds(),
            crate::test_support::oauth_client_over(
                endpoints,
                crate::test_support::granting_limiter(),
            ),
            crate::test_support::unreachable_api(),
        ));
        KickPlatform::new(
            endpoints,
            manager,
            Arc::new(KickSendChat::new(crate::test_support::unreachable_api())),
            channel_info,
            realtime,
            ledger,
            timing,
        )
    }

    async fn next_banned_event(stream: &mut EventSubscription) -> Event {
        tokio::time::timeout(BANNED_STEP_DEADLINE, async {
            loop {
                let event = stream.recv().await.unwrap();
                if event.kind == event_kinds::MODERATION_BANNED {
                    return event;
                }
            }
        })
        .await
        .unwrap()
    }

    #[derive(Debug, Clone, Copy)]
    enum PeerEnding {
        Holds,
        ClosesWith(u16),
        DropsTheSocket,
    }

    async fn pusher_peer_ending(ending: PeerEnding) -> String {
        let (socket_base, release) = pusher_peer_ending_on_release(ending).await;
        release.notify_one();
        socket_base
    }

    async fn pusher_peer_ending_on_release(
        ending: PeerEnding,
    ) -> (String, Arc<tokio::sync::Notify>) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::protocol::CloseFrame;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        let release = Arc::new(tokio::sync::Notify::new());
        let released = Arc::clone(&release);
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(message)) = ws.next().await {
                if matches!(message, Message::Text(_)) {
                    break;
                }
            }
            ws.send(Message::Text(subscription_ack().into()))
                .await
                .unwrap();
            match ending {
                PeerEnding::Holds => {}
                PeerEnding::ClosesWith(code) => {
                    released.notified().await;
                    let frame = CloseFrame {
                        code: code.into(),
                        reason: "closed by the test peer".into(),
                    };
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the receiver may already be gone"
                    )]
                    let _ = ws.send(Message::Close(Some(frame))).await;
                }
                PeerEnding::DropsTheSocket => {
                    released.notified().await;
                    return;
                }
            }
            while let Some(Ok(_)) = ws.next().await {}
        });
        (format!("ws://{socket_addr}/app"), release)
    }

    fn link_announcement(event: &Event) -> Option<(String, Option<bool>)> {
        (event.kind == PlatformConnectionChanged::KIND).then(|| {
            (
                event.payload["state"].as_str().unwrap().to_owned(),
                event.payload["expected"].as_bool(),
            )
        })
    }

    async fn next_link_announcement(stream: &mut EventSubscription) -> (String, Option<bool>) {
        tokio::time::timeout(BANNED_STEP_DEADLINE, async {
            loop {
                if let Some(announcement) = link_announcement(&stream.recv().await.unwrap()) {
                    return announcement;
                }
            }
        })
        .await
        .unwrap()
    }

    async fn await_link_state(stream: &mut EventSubscription, state: &str) {
        while next_link_announcement(stream).await.0 != state {}
    }

    fn published_link_announcements(stream: &mut EventSubscription) -> Vec<(String, Option<bool>)> {
        use futures::FutureExt;

        let mut announcements = Vec::new();
        while let Some(Ok(event)) = stream.recv().now_or_never() {
            announcements.extend(link_announcement(&event));
        }
        announcements
    }

    const BEYOND_ANY_GUARD: StdDuration = StdDuration::from_secs(100 * 24 * 3600);
    const NO_PROGRESS_HORIZON: StdDuration = StdDuration::from_secs(3600);

    fn channel_found() -> wiremock::ResponseTemplate {
        wiremock::ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
            "id": 77,
            "chatroom": { "id": 4242 },
            "livestream": null
        }))
    }

    async fn pusher_peer_dropping_only_the_first_link() -> String {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut first_link = true;
            while let Ok((stream, _)) = listener.accept().await {
                let drops_after_subscribe = std::mem::replace(&mut first_link, false);
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    while let Some(Ok(message)) = ws.next().await {
                        if matches!(message, Message::Text(_)) {
                            break;
                        }
                    }
                    ws.send(Message::Text(subscription_ack().into()))
                        .await
                        .unwrap();
                    if drops_after_subscribe {
                        return;
                    }
                    while let Some(Ok(_)) = ws.next().await {}
                });
            }
        });
        format!("ws://{socket_addr}/app")
    }

    async fn channel_api_that_never_answers() -> (String, Arc<tokio::sync::Notify>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = listener.local_addr().unwrap();
        let requested = Arc::new(tokio::sync::Notify::new());
        let requested_signal = Arc::clone(&requested);
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
                requested_signal.notify_one();
            }
        });
        (format!("http://{api_addr}"), requested)
    }

    async fn platform_with_a_connect_in_flight() -> (
        Arc<KickPlatform>,
        tokio::task::JoinHandle<Result<(), PlatformError>>,
    ) {
        let (api_base, requested) = channel_api_that_never_answers().await;
        let platform = Arc::new(platform_on(
            pusher_peer_ending(PeerEnding::Holds).await,
            api_base,
            crate::test_support::MemoryBanLedger::shared(),
        ));
        let connecting = Arc::clone(&platform);
        let in_flight = tokio::spawn(async move { connecting.connect().await });
        tokio::time::timeout(BANNED_STEP_DEADLINE, requested.notified())
            .await
            .unwrap();
        (platform, in_flight)
    }

    async fn pusher_peer_that_never_acknowledges() -> (String, Arc<tokio::sync::Notify>) {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        let subscribed = Arc::new(tokio::sync::Notify::new());
        let signal = Arc::clone(&subscribed);
        tokio::spawn(async move {
            let mut links = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                let signal = Arc::clone(&signal);
                links.push(tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    while let Some(Ok(message)) = ws.next().await {
                        if matches!(message, Message::Text(_)) {
                            signal.notify_one();
                            break;
                        }
                    }
                    while let Some(Ok(_)) = ws.next().await {}
                }));
            }
        });
        (format!("ws://{socket_addr}/app"), subscribed)
    }

    async fn primed_channel_info() -> (Arc<ChannelInfoFetcher>, wiremock::MockServer) {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/channels/streamer"))
            .respond_with(channel_found())
            .mount(&server)
            .await;
        let fetcher = Arc::new(crate::test_support::channel_info_at(&server.uri()));
        fetcher.fetch("streamer").await.unwrap();
        (fetcher, server)
    }

    async fn pusher_peer_answering_only_the_first_link()
    -> (String, tokio::sync::mpsc::UnboundedReceiver<usize>) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        let (accepted_tx, accepted_rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut held = Vec::new();
            let mut accepted = 0_usize;
            while let Ok((stream, _)) = listener.accept().await {
                accepted += 1;
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = accepted_tx.send(accepted);
                if accepted > 1 {
                    held.push(stream);
                    continue;
                }
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    while let Some(Ok(message)) = ws.next().await {
                        if matches!(message, Message::Text(_)) {
                            break;
                        }
                    }
                    ws.send(Message::Text(subscription_ack().into()))
                        .await
                        .unwrap();
                });
            }
        });
        (format!("ws://{socket_addr}/app"), accepted_rx)
    }

    async fn silent_pusher_socket() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        format!("ws://{socket_addr}/app")
    }

    const PUSHER_CONNECT_BOUND: StdDuration = StdDuration::from_millis(100);
    const ACK_BOUND: StdDuration = StdDuration::from_millis(50);
    const REDIAL_BACKOFF: StdDuration = StdDuration::from_millis(1);

    struct PathTap(tokio::sync::mpsc::UnboundedSender<String>);

    impl tokio_tungstenite::tungstenite::handshake::server::Callback for PathTap {
        fn on_request(
            self,
            request: &tokio_tungstenite::tungstenite::handshake::server::Request,
            response: tokio_tungstenite::tungstenite::handshake::server::Response,
        ) -> Result<
            tokio_tungstenite::tungstenite::handshake::server::Response,
            tokio_tungstenite::tungstenite::handshake::server::ErrorResponse,
        > {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = self.0.send(request.uri().path().to_owned());
            Ok(response)
        }
    }

    async fn pusher_peer_rejecting_the_first_link_with(
        code: u16,
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::protocol::CloseFrame;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        let (paths_tx, paths_rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut first_link = true;
            while let Ok((stream, _)) = listener.accept().await {
                let rejects = std::mem::replace(&mut first_link, false);
                let tap = PathTap(paths_tx.clone());
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(stream, tap).await else {
                        return;
                    };
                    while let Some(Ok(message)) = ws.next().await {
                        if matches!(message, Message::Text(_)) {
                            break;
                        }
                    }
                    if rejects {
                        let frame = CloseFrame {
                            code: code.into(),
                            reason: "Application does not exist".into(),
                        };
                        #[expect(
                            clippy::let_underscore_must_use,
                            reason = "the receiver may already be gone"
                        )]
                        let _ = ws.send(Message::Close(Some(frame))).await;
                    } else {
                        ws.send(Message::Text(subscription_ack().into()))
                            .await
                            .unwrap();
                    }
                    while let Some(Ok(_)) = ws.next().await {}
                });
            }
        });
        (format!("ws://{socket_addr}/app"), paths_rx)
    }

    async fn platform_offered(
        socket_base: String,
        offers: &[(&str, &str)],
        store: Arc<crate::test_support::MemoryRealtimeConnections>,
    ) -> (KickPlatform, wiremock::MockServer) {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/channels/streamer"))
            .respond_with(channel_found())
            .mount(&server)
            .await;
        for (position, (app_key, cluster)) in offers.iter().enumerate() {
            let offer = Mock::given(method("POST"))
                .and(path("/realtime/channels/77/chat/connection"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(
                        serde_json::json!({ "data": { "connections": [{
                        "provider": "pusher",
                        "credentials": { "app_key": app_key, "cluster": cluster }
                    }] } }),
                    ),
                );
            let offer = if position + 1 < offers.len() {
                offer.up_to_n_times(1)
            } else {
                offer
            };
            offer.mount(&server).await;
        }
        let endpoints = endpoints_on(socket_base, server.uri());
        let platform = platform_sharing_timed(
            &endpoints,
            Arc::new(crate::test_support::channel_info_at(&server.uri())),
            crate::test_support::realtime_at(&server.uri(), store),
            crate::test_support::MemoryBanLedger::shared(),
            PusherTiming {
                reconnect_backoff_base: REDIAL_BACKOFF,
                reconnect_backoff_cap: REDIAL_BACKOFF,
                ..PusherTiming::default()
            },
        );
        (platform, server)
    }

    mod send_reply {
        use super::*;

        #[tokio::test]
        async fn posts_text_with_parent_message_id() {
            use wiremock::matchers::method;
            use wiremock::{Mock, MockServer, ResponseTemplate};

            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(serde_json::json!({ "data": { "is_sent": true } })),
                )
                .mount(&server)
                .await;
            let p = platform(
                repo_with_valid_creds(),
                crate::test_support::api_at(&server.uri()),
            );

            p.send_reply("chan", "parent-7", "hello").await.unwrap();

            let reqs = server.received_requests().await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
            assert_eq!(body["content"], "hello");
            assert_eq!(body["reply_to_message_id"], "parent-7");
        }
    }

    mod routed_send {
        use super::*;

        #[derive(Clone, Copy)]
        enum Route {
            Message,
            Reply,
        }

        #[rstest]
        #[case::message(Route::Message)]
        #[case::reply(Route::Reply)]
        #[tokio::test]
        async fn reports_answered_message_id(#[case] route: Route) {
            use wiremock::matchers::method;
            use wiremock::{Mock, MockServer, ResponseTemplate};

            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(
                        serde_json::json!({ "data": { "is_sent": true, "message_id": "k-77" } }),
                    ),
                )
                .mount(&server)
                .await;
            let p = platform(
                repo_with_valid_creds(),
                crate::test_support::api_at(&server.uri()),
            );

            let sent = match route {
                Route::Message => p.send_message("chan", "hello").await,
                Route::Reply => p.send_reply("chan", "parent-7", "hello").await,
            }
            .unwrap();

            assert_eq!(
                sent,
                forge_platform_core::SentChat {
                    sent_as: None,
                    message_id: Some("k-77".to_owned()),
                }
            );
        }

        fn ok_answer(data: serde_json::Value) -> wiremock::ResponseTemplate {
            wiremock::ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(serde_json::json!({ "data": data }))
        }

        #[rstest]
        #[case::sent(ok_answer(serde_json::json!({ "is_sent": true })))]
        #[case::not_sent(ok_answer(serde_json::json!({ "is_sent": false })))]
        #[case::no_flag(ok_answer(serde_json::json!({})))]
        #[case::unauthorized(wiremock::ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED))]
        #[case::forbidden(wiremock::ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN))]
        #[case::server_error(wiremock::ResponseTemplate::new(
            reqwest::StatusCode::INTERNAL_SERVER_ERROR
        ))]
        #[tokio::test]
        async fn classifies_answer_like_send_step(#[case] answer: wiremock::ResponseTemplate) {
            use wiremock::matchers::method;
            use wiremock::{Mock, MockServer};

            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(answer)
                .mount(&server)
                .await;
            let p = platform(
                repo_with_valid_creds(),
                crate::test_support::api_at(&server.uri()),
            );

            let routed = p
                .send_message("chan", "hello")
                .await
                .err()
                .map(|error| error.delivery());
            let stepped = step_delivery(&server).await;

            assert_eq!(routed, stepped);
        }
    }

    mod observed_ban {
        use super::*;

        #[tokio::test]
        async fn is_recorded_before_publish() {
            use futures::FutureExt;

            let ledger = Arc::new(GatedBanLedger::default());
            let (platform, _server) = platform_on_chat(
                user_banned_frame(None),
                Arc::clone(&ledger) as Arc<dyn BanLedgerRepo>,
            )
            .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();

            tokio::time::timeout(BANNED_STEP_DEADLINE, ledger.entered.notified())
                .await
                .unwrap();
            let mut published_while_recording = Vec::new();
            while let Some(Ok(event)) = stream.recv().now_or_never() {
                published_while_recording.push(event.kind);
            }
            ledger.release.notify_one();

            assert!(
                !published_while_recording
                    .iter()
                    .any(|kind| kind == event_kinds::MODERATION_BANNED),
                "published before the ledger write finished: {published_while_recording:?}"
            );
            next_banned_event(&mut stream).await;
            platform.disconnect().await.unwrap();
        }

        #[tokio::test]
        async fn is_published_when_ledger_write_fails() {
            let (platform, _server) = platform_on_chat(
                user_banned_frame(None),
                Arc::new(crate::test_support::MemoryBanLedger::failing_on(
                    crate::test_support::LedgerOp::Upsert,
                )),
            )
            .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();

            let event = next_banned_event(&mut stream).await;
            platform.disconnect().await.unwrap();

            assert_eq!(event.payload["banned_user"]["id"], 77);
        }

        #[rstest]
        #[case::permanent(None, None)]
        #[case::timed(Some(600), Some(Duration::minutes(10)))]
        #[tokio::test]
        async fn is_recorded_under_connected_broadcaster(
            #[case] duration_secs: Option<u64>,
            #[case] expected_term: Option<Duration>,
        ) {
            let ledger = Arc::new(crate::test_support::MemoryBanLedger::default());
            let (platform, _server) = platform_on_chat(
                user_banned_frame(duration_secs),
                Arc::clone(&ledger) as Arc<dyn BanLedgerRepo>,
            )
            .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();

            next_banned_event(&mut stream).await;
            platform.disconnect().await.unwrap();

            let stored = ledger
                .stored(&forge_storage::BanLedgerKey {
                    platform: forge_types::PlatformId::Kick,
                    channel_id: "42".to_owned(),
                    viewer_id: "77".to_owned(),
                })
                .unwrap();
            assert_eq!(
                (
                    stored.origin,
                    stored
                        .expires_at
                        .map(|expires_at| expires_at - stored.banned_at),
                ),
                (forge_storage::BanOrigin::Observed, expected_term)
            );
        }
    }

    mod link {
        use super::*;

        #[tokio::test]
        async fn reconnect_during_backoff_ends_on_connected() {
            use wiremock::matchers::method;
            use wiremock::{Mock, MockServer};

            let channel_api = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(channel_found())
                .mount(&channel_api)
                .await;
            let platform = platform_on_timed(
                pusher_peer_dropping_only_the_first_link().await,
                channel_api.uri(),
                crate::test_support::MemoryBanLedger::shared(),
                PusherTiming {
                    reconnect_backoff_base: BEYOND_ANY_GUARD,
                    reconnect_backoff_cap: BEYOND_ANY_GUARD,
                    ..PusherTiming::default()
                },
            );
            let mut stream = platform.events();
            platform.connect().await.unwrap();
            await_link_state(&mut stream, "reconnecting").await;

            platform.connect().await.unwrap();
            await_link_state(&mut stream, "connected").await;
            platform.disconnect().await.unwrap();

            let after_connected: Vec<String> = published_link_announcements(&mut stream)
                .into_iter()
                .map(|(state, _)| state)
                .collect();
            assert_eq!(after_connected, ["disconnected"]);
        }

        #[tokio::test]
        async fn disconnect_during_backoff_announces_expected_once_without_waiting() {
            let (platform, _server) = platform_on_socket_timed(
                pusher_peer_ending(PeerEnding::DropsTheSocket).await,
                crate::test_support::MemoryBanLedger::shared(),
                PusherTiming {
                    session_stop_grace: BEYOND_ANY_GUARD,
                    reconnect_backoff_base: BEYOND_ANY_GUARD,
                    reconnect_backoff_cap: BEYOND_ANY_GUARD,
                    ..PusherTiming::default()
                },
            )
            .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();
            await_link_state(&mut stream, "reconnecting").await;
            published_link_announcements(&mut stream);

            tokio::time::timeout(BANNED_STEP_DEADLINE, platform.disconnect())
                .await
                .expect("disconnect waited out the reconnect backoff")
                .unwrap();

            assert_eq!(
                published_link_announcements(&mut stream),
                vec![("disconnected".to_owned(), Some(true))]
            );
        }

        #[tokio::test]
        async fn disconnect_resolves_in_flight_connect_ok() {
            let (platform, in_flight) = platform_with_a_connect_in_flight().await;

            platform.disconnect().await.unwrap();
            let resolved = tokio::time::timeout(NO_PROGRESS_HORIZON, in_flight).await;

            assert_eq!(
                (
                    matches!(resolved, Ok(Ok(Ok(())))),
                    platform.connection_state()
                ),
                (true, ConnectionState::Disconnected)
            );
        }

        #[tokio::test]
        async fn superseded_connect_resolves_ok() {
            let (platform, superseded) = platform_with_a_connect_in_flight().await;

            let newer = Arc::clone(&platform);
            let _newer = tokio::spawn(async move { newer.connect().await });
            let resolved = tokio::time::timeout(NO_PROGRESS_HORIZON, superseded).await;
            platform.disconnect().await.unwrap();

            assert!(matches!(resolved, Ok(Ok(Ok(())))), "{resolved:?}");
        }

        #[tokio::test]
        async fn stays_connecting_until_subscription_ack() {
            let (socket_base, subscribed) = pusher_peer_that_never_acknowledges().await;
            let (platform, _server) =
                platform_on_socket(socket_base, crate::test_support::MemoryBanLedger::shared())
                    .await;
            platform.connect().await.unwrap();
            tokio::time::timeout(BANNED_STEP_DEADLINE, subscribed.notified())
                .await
                .unwrap();

            let state = platform.connection_state();
            platform.disconnect().await.unwrap();

            assert_eq!(state, ConnectionState::Connecting);
        }

        #[tokio::test]
        async fn reconnects_at_ack_deadline_without_announcing_connected() {
            let (socket_base, subscribed) = pusher_peer_that_never_acknowledges().await;
            let (platform, _server) = platform_on_socket_timed(
                socket_base,
                crate::test_support::MemoryBanLedger::shared(),
                PusherTiming {
                    subscription_ack_timeout: ACK_BOUND,
                    ..PusherTiming::default()
                },
            )
            .await;
            let mut stream = platform.events();
            let started = tokio::time::Instant::now();
            platform.connect().await.unwrap();
            tokio::time::timeout(BANNED_STEP_DEADLINE, subscribed.notified())
                .await
                .unwrap();

            let mut announced = Vec::new();
            loop {
                let (state, _) = next_link_announcement(&mut stream).await;
                let reconnecting = state == "reconnecting";
                announced.push(state);
                if reconnecting {
                    break;
                }
            }
            let waited = started.elapsed();
            platform.disconnect().await.unwrap();

            assert_eq!(announced, ["connecting", "reconnecting"]);
            assert!(waited >= ACK_BOUND, "waited {waited:?}");
        }

        #[tokio::test]
        async fn first_connect_to_silent_socket_fails_as_network_after_connect_bound() {
            let (channel_info, server) = primed_channel_info().await;
            let endpoints = endpoints_on(silent_pusher_socket().await, server.uri());
            let platform = platform_sharing_timed(
                &endpoints,
                channel_info,
                crate::test_support::offline_realtime_with_stored_settings(),
                crate::test_support::MemoryBanLedger::shared(),
                PusherTiming {
                    connect_timeout: PUSHER_CONNECT_BOUND,
                    ..PusherTiming::default()
                },
            );
            let started = tokio::time::Instant::now();

            let result = platform.connect().await;
            let waited = started.elapsed();

            assert!(
                matches!(&result, Err(PlatformError::Network { reason }) if reason.contains("timed out after")),
                "{result:?}"
            );
            assert!(waited >= PUSHER_CONNECT_BOUND, "waited {waited:?}");
            assert_eq!(platform.connection_state(), ConnectionState::Disconnected);
        }

        #[tokio::test]
        async fn timed_out_redial_backs_off_then_dials_again() {
            let mut connect_bound = PUSHER_CONNECT_BOUND;
            let (platform, mut accepted, _server) = loop {
                let (channel_info, server) = primed_channel_info().await;
                let (socket_base, accepted) = pusher_peer_answering_only_the_first_link().await;
                let endpoints = endpoints_on(socket_base, server.uri());
                let platform = platform_sharing_timed(
                    &endpoints,
                    channel_info,
                    crate::test_support::offline_realtime_with_stored_settings(),
                    crate::test_support::MemoryBanLedger::shared(),
                    PusherTiming {
                        connect_timeout: connect_bound,
                        reconnect_backoff_base: REDIAL_BACKOFF,
                        reconnect_backoff_cap: REDIAL_BACKOFF,
                        ..PusherTiming::default()
                    },
                );
                if platform.connect().await.is_ok() {
                    break (platform, accepted, server);
                }
                connect_bound *= 2;
                assert!(
                    connect_bound < BANNED_STEP_DEADLINE,
                    "the first link never connected"
                );
            };
            let first_redial = tokio::time::timeout(BANNED_STEP_DEADLINE, async {
                while accepted.recv().await.unwrap() < 2 {}
            })
            .await;

            let second_redial = tokio::time::timeout(BANNED_STEP_DEADLINE, accepted.recv())
                .await
                .ok()
                .flatten();
            let state = platform.connection_state();
            platform.disconnect().await.unwrap();

            assert!(first_redial.is_ok(), "the lost link was never redialled");
            assert_eq!(
                (second_redial, state),
                (Some(3), ConnectionState::Reconnecting)
            );
        }

        async fn connected_on_holding_peer() -> (KickPlatform, wiremock::MockServer) {
            let (platform, server) = platform_on_socket(
                pusher_peer_ending(PeerEnding::Holds).await,
                crate::test_support::MemoryBanLedger::shared(),
            )
            .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();
            await_link_state(&mut stream, "connected").await;
            (platform, server)
        }

        #[tokio::test]
        async fn late_receiver_reads_connected() {
            let (platform, _server) = connected_on_holding_peer().await;

            let state = *platform.state_receiver().borrow();
            platform.disconnect().await.unwrap();

            assert_eq!(state, ConnectionState::Connected);
        }

        #[tokio::test]
        async fn late_receiver_reads_disconnected() {
            let (platform, _server) = connected_on_holding_peer().await;

            platform.disconnect().await.unwrap();

            assert_eq!(
                *platform.state_receiver().borrow(),
                ConnectionState::Disconnected
            );
        }

        #[tokio::test]
        async fn requested_close_leaves_connected_as_expected() {
            let (platform, _server) = platform_on_socket(
                pusher_peer_ending(PeerEnding::Holds).await,
                crate::test_support::MemoryBanLedger::shared(),
            )
            .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();
            await_link_state(&mut stream, "connected").await;

            platform.disconnect().await.unwrap();

            assert_eq!(
                next_link_announcement(&mut stream).await,
                ("disconnected".to_owned(), Some(true))
            );
        }

        #[rstest]
        #[case::reconnect_code_floor(PeerEnding::ClosesWith(4200), true)]
        #[case::reconnect_code_ceiling(PeerEnding::ClosesWith(4299), true)]
        #[case::below_reconnect_codes(PeerEnding::ClosesWith(4199), false)]
        #[case::above_reconnect_codes(PeerEnding::ClosesWith(4300), false)]
        #[case::error_code(PeerEnding::ClosesWith(4100), false)]
        #[case::normal_close(PeerEnding::ClosesWith(1000), false)]
        #[case::dropped_socket(PeerEnding::DropsTheSocket, false)]
        #[tokio::test]
        async fn peer_ending_reconnects_with_expected_flag(
            #[case] ending: PeerEnding,
            #[case] expected: bool,
        ) {
            let (socket_base, release) = pusher_peer_ending_on_release(ending).await;
            let (platform, _server) =
                platform_on_socket(socket_base, crate::test_support::MemoryBanLedger::shared())
                    .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();
            await_link_state(&mut stream, "connected").await;

            release.notify_one();

            let announcement = next_link_announcement(&mut stream).await;
            platform.disconnect().await.unwrap();
            assert_eq!(announcement, ("reconnecting".to_owned(), Some(expected)));
        }
    }

    mod settings {
        use super::*;

        #[tokio::test]
        async fn connect_fails_as_unavailable_without_offered_or_stored_settings() {
            let (channel_info, server) = primed_channel_info().await;
            let endpoints = endpoints_on("ws://127.0.0.1:0/app".to_owned(), server.uri());
            let platform = platform_sharing(
                &endpoints,
                channel_info,
                crate::test_support::offline_realtime(),
                crate::test_support::MemoryBanLedger::shared(),
            );

            let result = platform.connect().await;

            assert_eq!(
                (
                    matches!(result, Err(PlatformError::Network { .. })),
                    platform.connection_state(),
                    platform.connect_failure(),
                ),
                (
                    true,
                    ConnectionState::Disconnected,
                    Some(messages::chat_settings_unavailable())
                )
            );
        }

        #[rstest]
        #[case::code_4000(4000)]
        #[case::code_4001(4001)]
        #[case::code_4099(4099)]
        #[tokio::test]
        async fn rejection_without_alternative_stops_disconnected_as_rejected(#[case] code: u16) {
            let (socket_base, _paths) = pusher_peer_rejecting_the_first_link_with(code).await;
            let store = Arc::new(crate::test_support::MemoryRealtimeConnections::holding(
                crate::test_support::STORED_APP_KEY,
                crate::test_support::STORED_CLUSTER,
            ));
            let (platform, _server) = platform_offered(
                socket_base,
                &[(
                    crate::test_support::STORED_APP_KEY,
                    crate::test_support::STORED_CLUSTER,
                )],
                store,
            )
            .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();

            let mut announced = Vec::new();
            let last = loop {
                let announcement = next_link_announcement(&mut stream).await;
                if announcement.0 == "disconnected" {
                    break announcement;
                }
                announced.push(announcement.0);
            };

            assert_eq!(
                (
                    announced.contains(&"reconnecting".to_owned()),
                    last.1,
                    platform.connect_failure(),
                ),
                (false, Some(false), Some(messages::chat_settings_rejected()))
            );
            platform.disconnect().await.unwrap();
        }

        async fn connected_after_rejected_first_offer() -> (
            Vec<String>,
            Arc<crate::test_support::MemoryRealtimeConnections>,
        ) {
            let (socket_base, mut paths) = pusher_peer_rejecting_the_first_link_with(4001).await;
            let store = Arc::new(crate::test_support::MemoryRealtimeConnections::default());
            let (platform, _server) = platform_offered(
                socket_base,
                &[("firstkey", "us2"), ("secondkey", "us2")],
                Arc::clone(&store),
            )
            .await;
            let mut stream = platform.events();
            platform.connect().await.unwrap();

            await_link_state(&mut stream, "connected").await;
            let mut dialled = Vec::new();
            while let Ok(dialled_path) = paths.try_recv() {
                dialled.push(dialled_path);
            }
            platform.disconnect().await.unwrap();
            (dialled, store)
        }

        #[tokio::test]
        async fn rejection_redials_with_offered_alternative() {
            let (dialled, _store) = connected_after_rejected_first_offer().await;

            assert_eq!(
                dialled,
                vec!["/app/firstkey".to_owned(), "/app/secondkey".to_owned()]
            );
        }

        #[tokio::test]
        async fn rejection_stores_accepted_alternative() {
            let (_dialled, store) = connected_after_rejected_first_offer().await;

            assert_eq!(
                store.stored(),
                Some(crate::test_support::pusher("secondkey", "us2"))
            );
        }
    }
}
