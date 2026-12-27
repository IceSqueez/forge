use crate::error::TwitchError;
use std::sync::Arc;

use async_trait::async_trait;
use forge_events::ConnectionState;
use forge_events::{EventChannel, EventPublisher, EventSubscription};
use forge_net::Gateway;
use forge_platform_core::{
    ChatPlatform, ChatSendFailure, ChatSendOutcome, PlatformError, SenderPreference,
    credential_storage_error,
};
use forge_storage::CredentialsRepo;
use tokio::sync::{Mutex, OnceCell, watch};

use crate::account::identity::SelfIdentity;
use crate::bot_account::TwitchBotAccount;
use crate::chat::{ChatSessionState, TwitchChat, TwitchChatHandle};
use crate::chat_sender::{ChatDelivery, ChatSenders, DeliveredChat};
use crate::config::{ChatSessionConfig, ClientSettings};
use crate::credentials::load;
use crate::credentials_manager::TwitchCredentialsManager;
use crate::helix::{HelixHttpTransport, HelixTokenRefresher, HelixTokenSource, HelixTransport};
use crate::lifecycle::TwitchLifecycle;
use crate::subscriptions::SubscriptionTracker;
use crate::undelivered_chat::UndeliveredChat;
use crate::vocabulary::PLATFORM_ID;

pub(crate) const EVENT_CHANNEL_CAPACITY: usize = forge_events::PLATFORM_EVENT_CHANNEL_CAPACITY;

pub struct TwitchPlatform {
    client: ClientSettings,
    identity: Arc<SelfIdentity>,
    events: Arc<EventChannel>,
    creds: Arc<dyn CredentialsRepo>,
    credentials_manager: Arc<TwitchCredentialsManager>,
    tracker: SubscriptionTracker,
    helix: Gateway,
    lifecycle: TwitchLifecycle,
    state_tx: watch::Sender<ChatSessionState>,
    session: Mutex<Option<TwitchChatHandle>>,
    transport: OnceCell<Arc<dyn HelixTransport>>,
    bot: Option<Arc<TwitchBotAccount>>,
}

impl TwitchPlatform {
    pub(crate) fn new(
        client: ClientSettings,
        identity: Arc<SelfIdentity>,
        creds: Arc<dyn CredentialsRepo>,
        credentials_manager: Arc<TwitchCredentialsManager>,
        tracker: SubscriptionTracker,
        helix: Gateway,
        lifecycle: TwitchLifecycle,
    ) -> Self {
        Self {
            client,
            identity,
            events: Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY)),
            creds,
            credentials_manager,
            tracker,
            helix,
            lifecycle,
            state_tx: watch::channel(ChatSessionState::Disconnected).0,
            session: Mutex::new(None),
            transport: OnceCell::new(),
            bot: None,
        }
    }

    pub(crate) fn with_bot(mut self, bot: Arc<TwitchBotAccount>) -> Self {
        self.bot = Some(bot);
        self
    }

    pub(crate) fn publisher(&self) -> Arc<dyn EventPublisher> {
        self.events.clone()
    }

    pub(crate) fn session_states(&self) -> watch::Receiver<ChatSessionState> {
        self.state_tx.subscribe()
    }

    pub(crate) fn session_config(&self) -> Result<ChatSessionConfig, TwitchError> {
        Ok(self.client.session_for(self.identity.broadcaster()?))
    }

    pub(crate) fn credentials(&self) -> &Arc<dyn CredentialsRepo> {
        &self.creds
    }

    pub(crate) fn credentials_manager(&self) -> &Arc<TwitchCredentialsManager> {
        &self.credentials_manager
    }

    pub(crate) fn tracker(&self) -> &SubscriptionTracker {
        &self.tracker
    }

    pub(crate) fn helix_gateway(&self) -> &Gateway {
        &self.helix
    }

    pub(crate) fn lifecycle(&self) -> &TwitchLifecycle {
        &self.lifecycle
    }

    async fn helix_transport(&self) -> Result<Arc<dyn HelixTransport>, PlatformError> {
        self.transport
            .get_or_try_init(|| async {
                let transport: Arc<dyn HelixTransport> = Arc::new(
                    HelixHttpTransport::new(
                        self.helix.clone(),
                        self.client.client_id.clone(),
                        Arc::clone(&self.credentials_manager) as Arc<dyn HelixTokenSource>,
                    )
                    .with_refresher(
                        Arc::clone(&self.credentials_manager) as Arc<dyn HelixTokenRefresher>
                    ),
                );
                Ok::<Arc<dyn HelixTransport>, PlatformError>(transport)
            })
            .await
            .cloned()
    }

    async fn senders(&self) -> Result<ChatSenders, PlatformError> {
        Ok(
            ChatSenders::new(self.helix_transport().await?, Arc::clone(&self.identity))
                .with_bot(self.bot.clone()),
        )
    }

    async fn deliver(
        &self,
        delivery: ChatDelivery<'_>,
        preference: SenderPreference,
    ) -> Result<DeliveredChat, ChatSendFailure> {
        self.senders()
            .await
            .map_err(ChatSendFailure::before_hand_off)?
            .deliver_tracked(delivery, preference, self.events.as_ref())
            .await
            .map_err(UndeliveredChat::into_failure)
    }
}

#[async_trait]
impl ChatPlatform for TwitchPlatform {
    fn connection_state(&self) -> ConnectionState {
        self.state_tx.borrow().to_connection_state()
    }

    async fn connect(&self) -> Result<(), PlatformError> {
        load(self.creds.as_ref())
            .await
            .map_err(|e| credential_storage_error(PLATFORM_ID, e.stored_secret_unrecoverable(), e))?
            .ok_or_else(|| PlatformError::ReauthRequired {
                platform: PLATFORM_ID.to_owned(),
            })?;

        let config = self
            .session_config()
            .map_err(TwitchError::into_platform_error)?;
        let mut session = self.session.lock().await;
        if let Some(previous) = session.take() {
            previous.shutdown().await;
        }
        *session = Some(
            TwitchChat::new(
                Arc::clone(&self.credentials_manager),
                self.helix.clone(),
                config,
                self.publisher(),
                self.tracker.clone(),
                self.lifecycle.clone(),
            )
            .with_bot(self.bot.clone())
            .start_reporting_to(self.state_tx.clone()),
        );
        Ok(())
    }

    async fn disconnect(&self) -> Result<(), PlatformError> {
        let mut session = self.session.lock().await;
        if let Some(handle) = session.take() {
            handle.shutdown().await;
        }
        Ok(())
    }

    async fn send_message(&self, channel: &str, text: &str) -> ChatSendOutcome {
        self.send_message_as(channel, text, SenderPreference::Default)
            .await
    }

    async fn send_reply(
        &self,
        channel: &str,
        reply_parent_message_id: &str,
        text: &str,
    ) -> ChatSendOutcome {
        self.send_reply_as(
            channel,
            reply_parent_message_id,
            text,
            SenderPreference::Default,
        )
        .await
    }

    async fn send_whisper(&self, recipient_login: &str, text: &str) -> ChatSendOutcome {
        self.send_whisper_as(recipient_login, text, SenderPreference::Default)
            .await
    }

    async fn send_message_as(
        &self,
        _channel: &str,
        text: &str,
        sender: SenderPreference,
    ) -> ChatSendOutcome {
        self.deliver(ChatDelivery::Message { text }, sender)
            .await
            .map(DeliveredChat::into_sent_chat)
    }

    async fn send_reply_as(
        &self,
        _channel: &str,
        reply_parent_message_id: &str,
        text: &str,
        sender: SenderPreference,
    ) -> ChatSendOutcome {
        self.deliver(
            ChatDelivery::Reply {
                text,
                parent_message_id: reply_parent_message_id,
            },
            sender,
        )
        .await
        .map(DeliveredChat::into_sent_chat)
    }

    async fn send_whisper_as(
        &self,
        recipient_login: &str,
        text: &str,
        sender: SenderPreference,
    ) -> ChatSendOutcome {
        self.deliver(
            ChatDelivery::WhisperToLogin {
                login: recipient_login,
                text,
            },
            sender,
        )
        .await
        .map(DeliveredChat::into_sent_chat)
    }

    fn events(&self) -> EventSubscription {
        self.events.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{
        MockCreds, MockTransport, SELF_USER_ID, TOKEN_SENTINEL, unreachable_twitch_endpoints,
        users_fixture,
    };

    fn platform_over(transport: &Arc<MockTransport>) -> TwitchPlatform {
        platform_on(Arc::clone(transport) as Arc<dyn HelixTransport>)
    }

    fn platform_on(transport: Arc<dyn HelixTransport>) -> TwitchPlatform {
        let creds: Arc<dyn CredentialsRepo> = Arc::new(MockCreds::with_identity());
        let platform = TwitchPlatform::new(
            ClientSettings {
                client_id: "test-client".to_owned(),
                endpoints: unreachable_twitch_endpoints(),
            },
            crate::test_support::self_identity(),
            Arc::clone(&creds),
            Arc::new(TwitchCredentialsManager::new(
                crate::test_support::unreachable_oauth_client("test-client"),
                creds,
            )),
            SubscriptionTracker::default(),
            crate::test_support::unreachable_helix_gateway(),
            TwitchLifecycle::new(),
        );
        platform.transport.set(transport).ok().unwrap();
        platform
    }

    fn whisper_transport() -> Arc<MockTransport> {
        Arc::new(MockTransport::returning_sequence(vec![
            users_fixture("555"),
            Ok(serde_json::Value::Null),
        ]))
    }

    mod events {
        use super::*;

        #[tokio::test]
        async fn delivers_raid_sized_burst_published_before_first_read_in_order() {
            const RAID_BURST: usize = 1000;
            let platform = platform_over(&Arc::new(MockTransport::returning(users_fixture("555"))));
            let mut events = platform.events();
            let publisher = platform.publisher();

            for index in 0..RAID_BURST {
                publisher.publish(forge_events::Event::new(
                    forge_events::EventSource::Twitch,
                    "twitch.channel.chat.message",
                    serde_json::json!({ "index": index }),
                ));
            }

            let mut received = Vec::with_capacity(RAID_BURST);
            for _ in 0..RAID_BURST {
                received.push(events.recv().await.unwrap().payload["index"].clone());
            }
            let expected: Vec<serde_json::Value> = (0..RAID_BURST)
                .map(|index| serde_json::json!(index))
                .collect();
            assert_eq!(received, expected);
        }
    }

    mod send_whisper {
        use super::*;

        #[tokio::test]
        async fn posts_helix_whisper_from_signed_in_user() {
            let transport = whisper_transport();
            let platform = platform_over(&transport);

            platform.send_whisper("viewer", "psst").await.unwrap();

            let whisper = transport.last_request();
            assert_eq!(
                (
                    whisper.path,
                    whisper
                        .query
                        .contains(&("from_user_id".to_owned(), SELF_USER_ID.to_owned()))
                ),
                ("/helix/whispers", true),
                "got {:?}",
                whisper.query
            );
        }

        #[tokio::test]
        async fn never_reaches_public_chat() {
            let transport = whisper_transport();
            let platform = platform_over(&transport);

            platform.send_whisper("viewer", "psst").await.unwrap();

            let paths: Vec<&str> = (0..transport.call_count())
                .map(|index| transport.request(index).path)
                .collect();
            assert!(!paths.contains(&"/helix/chat/messages"), "got {paths:?}");
        }

        #[tokio::test]
        async fn empty_recipient_maps_to_refused_platform_error() {
            let transport = Arc::new(MockTransport::returning(users_fixture("555")));
            let platform = platform_over(&transport);

            let err = platform.send_whisper("", "psst").await.unwrap_err();

            assert!(
                matches!(err.cause(), PlatformError::Refused { reason } if reason.contains("recipient")),
                "got {err:?}"
            );
        }

        #[tokio::test]
        async fn empty_recipient_makes_no_helix_call() {
            let transport = Arc::new(MockTransport::returning(users_fixture("555")));
            let platform = platform_over(&transport);

            platform.send_whisper("", "psst").await.unwrap_err();

            assert_eq!(transport.call_count(), 0);
        }

        async fn helix_failure_text() -> String {
            let transport = Arc::new(MockTransport::returning_sequence(vec![
                users_fixture("555"),
                Err(TwitchError::Http {
                    status: 403,
                    body: "missing user:manage:whispers".to_owned(),
                }),
            ]));
            let platform = platform_over(&transport);
            platform
                .send_whisper("viewer", "psst")
                .await
                .unwrap_err()
                .to_string()
        }

        #[tokio::test]
        async fn helix_failure_surfaces_status() {
            let text = helix_failure_text().await;

            assert!(text.contains("403"), "{text}");
        }

        #[tokio::test]
        async fn helix_failure_never_carries_token_or_url() {
            let text = helix_failure_text().await;

            assert!(
                !text.contains(TOKEN_SENTINEL) && !text.contains("api.twitch.tv"),
                "{text}"
            );
        }
    }

    mod send_reply {
        use super::*;

        #[tokio::test]
        async fn posts_parent_id_to_helix_chat() {
            let transport = Arc::new(MockTransport::returning(Ok(serde_json::json!({
                "data": [{ "message_id": "sent-1", "is_sent": true }]
            }))));
            let platform = platform_over(&transport);

            platform
                .send_reply("twitch", "parent-7", "hello")
                .await
                .unwrap();

            let request = transport.last_request();
            assert_eq!(
                (
                    request.path,
                    request.body.unwrap()["reply_parent_message_id"].clone()
                ),
                ("/helix/chat/messages", serde_json::json!("parent-7"))
            );
        }
    }

    mod into_platform_error {
        use rstest::rstest;

        use super::*;
        use crate::bot_account::BotUnavailable;

        #[rstest]
        #[case::dropped_send(
            TwitchError::MessageDropped {
                code: "channel_settings".to_owned(),
                message: "Followers-only mode is on.".to_owned(),
            },
            |e: &PlatformError| matches!(e, PlatformError::Refused { reason } if reason == "channel_settings: Followers-only mode is on.")
        )]
        #[case::bot_not_connected(
            TwitchError::BotNotConnected(BotUnavailable::NotConnected),
            |e: &PlatformError| matches!(e, PlatformError::Auth { reason } if reason.starts_with("bot not connected"))
        )]
        #[case::bot_phone_unverified(
            TwitchError::BotPhoneUnverified,
            |e: &PlatformError| matches!(e, PlatformError::Refused { reason } if reason.contains("verified phone"))
        )]
        #[case::message_forbidden(
            TwitchError::MessageForbidden("banned".to_owned()),
            |e: &PlatformError| matches!(e, PlatformError::Http { status: 403, body } if body == "banned")
        )]
        #[case::rate_limited(
            TwitchError::RateLimited,
            |e: &PlatformError| matches!(e, PlatformError::RateLimitExhausted)
        )]
        fn keeps_send_failure_cause(
            #[case] failure: TwitchError,
            #[case] expected: impl Fn(&PlatformError) -> bool,
        ) {
            let mapped = failure.into_platform_error();

            assert!(expected(&mapped), "got {mapped:?}");
        }
    }

    async fn reply_step_delivery(
        transport: Arc<dyn HelixTransport>,
    ) -> Option<forge_events::FailedDelivery> {
        use forge_events::TypedEvent;
        use forge_registry::{RunContext, SubActionRunner};

        let runner = crate::sub_actions::ReplyChatRunner::new(
            transport,
            crate::test_support::self_identity(),
        );
        let config = std::collections::BTreeMap::from([
            (
                "message".to_owned(),
                forge_types::Variant::String("hello".to_owned()),
            ),
            (
                "parent_message_id".to_owned(),
                forge_types::Variant::String("parent-7".to_owned()),
            ),
        ]);
        let stack = forge_types::ArgStack::new();
        let publisher = forge_events::test_support::CapturingPublisher::default();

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
            "the reply step published no send outcome"
        );
        events
            .iter()
            .find_map(forge_events::ChatSendFailed::from_event)
            .map(|failed| failed.delivery)
    }

    fn chat_entry(fields: serde_json::Value) -> wiremock::ResponseTemplate {
        wiremock::ResponseTemplate::new(reqwest::StatusCode::OK)
            .set_body_json(serde_json::json!({ "data": [fields] }))
    }

    fn dropped_chat(code: &str) -> wiremock::ResponseTemplate {
        chat_entry(serde_json::json!({
            "message_id": "",
            "is_sent": false,
            "drop_reason": { "code": code, "message": "dropped" }
        }))
    }

    mod reply_delivery {
        use reqwest::StatusCode;
        use rstest::rstest;
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        use super::*;

        #[rstest]
        #[case::sent(chat_entry(serde_json::json!({ "message_id": "m-1", "is_sent": true })))]
        #[case::dropped(dropped_chat("msg_duplicate"))]
        #[case::held_for_review(dropped_chat("automod_held"))]
        #[case::sent_flag_absent(chat_entry(serde_json::json!({ "message_id": "m-1" })))]
        #[case::bad_request(ResponseTemplate::new(StatusCode::BAD_REQUEST))]
        #[case::server_error(ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE))]
        #[tokio::test]
        async fn step_classifies_answer_like_routed_reply(#[case] answer: ResponseTemplate) {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(answer)
                .mount(&server)
                .await;
            let (transport, _bus) = crate::test_support::observed_helix_at(&server.uri());
            let transport = transport as Arc<dyn HelixTransport>;

            let routed = platform_on(Arc::clone(&transport))
                .deliver(
                    ChatDelivery::Reply {
                        text: "hello",
                        parent_message_id: "parent-7",
                    },
                    SenderPreference::Default,
                )
                .await
                .err()
                .map(|failure| failure.delivery());
            let stepped = reply_step_delivery(transport).await;

            assert_eq!(routed, stepped);
        }
    }
}
