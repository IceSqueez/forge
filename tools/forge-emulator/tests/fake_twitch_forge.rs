use forge_events::test_support::ForwardingPublisher;
use forge_platform_twitch::vocabulary::event_kinds as twitch_kinds;
use forge_platform_twitch::vocabulary::topics;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_emulator::fakes::twitch::{
    CredentialCheck, FakeTwitch, FakeTwitchConfig, Viewer, ViewerBadge,
};
use forge_emulator::fixture::TwitchAccount;
use forge_events::{Event, EventPublisher, EventSubscription};
use forge_events::{PlatformConnectionChanged, TypedEvent};
use forge_net::{Gateway, TokenBucketRateLimiter};
use forge_platform_core::{BuiltinControl, ChatPlatform, PlatformEndpoints};
use forge_platform_twitch::endpoint_surfaces::{TWITCH_API, TWITCH_EVENTSUB_SOCKET};
use forge_platform_twitch::{
    BroadcasterIdentity, ChatSessionConfig, ChatSessionState, ChatTiming, HELIX_BUDGET_CAPACITY,
    HELIX_BUDGET_WINDOW, HelixHttpTransport, HelixTokenSource, SubscriptionTracker,
    TWITCH_OAUTH_BUDGET_CAPACITY, TWITCH_OAUTH_BUDGET_WINDOW, TwitchAssembly, TwitchChat,
    TwitchChatHandle, TwitchCredentialsManager, TwitchError, TwitchIntegrationBundle,
    TwitchLifecycle, TwitchOAuthClient, helix_gateway, send_chat, twitch_oauth_gateway,
};
use forge_storage::CredentialsRepo;
use forge_types::{ChatPayload, OAuthToken, UserBadge};
use rstest::rstest;
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::support;
use support::http_status;

const DEADLINE: Duration = Duration::from_secs(30);
const CHAT_MESSAGE_KIND: &str = twitch_kinds::CHANNEL_CHAT_MESSAGE;
const CHAT_SUBSCRIPTION: &str = topics::CHANNEL_CHAT_MESSAGE;
const FOLLOW_SUBSCRIPTION: &str = topics::CHANNEL_FOLLOW;
const FOLLOW_KIND: &str = twitch_kinds::CHANNEL_FOLLOW;

struct FixedTokenSource(OAuthToken);

#[async_trait]
impl HelixTokenSource for FixedTokenSource {
    async fn access_token(&self) -> Result<OAuthToken, TwitchError> {
        Ok(self.0.clone())
    }
}

struct Forge {
    assembly: TwitchAssembly,
    creds: Arc<dyn CredentialsRepo>,
    config: ChatSessionConfig,
    bus: Arc<dyn EventPublisher>,
    events: mpsc::UnboundedReceiver<Event>,
}

impl Forge {
    async fn against(fake: &FakeTwitch, account: &TwitchAccount, access_token: &str) -> Self {
        let creds = support::twitch_credentials(account, access_token).await;
        let (tx, events) = mpsc::unbounded_channel();
        let bus: Arc<dyn EventPublisher> = Arc::new(ForwardingPublisher(tx));
        let (assembly, endpoints) =
            support::twitch_assembly(fake, account, Arc::clone(&creds), &bus);
        Self {
            assembly,
            creds,
            config: ChatSessionConfig {
                client_id: account.client_id.clone(),
                broadcaster: BroadcasterIdentity::new(
                    account.user_id.as_str(),
                    account.login.as_str(),
                )
                .unwrap(),
                endpoints,
                timing: ChatTiming::default(),
            },
            bus,
            events,
        }
    }

    fn start_chat(
        &self,
        lifecycle: &TwitchLifecycle,
        tracker: &SubscriptionTracker,
    ) -> TwitchChatHandle {
        let manager = Arc::new(TwitchCredentialsManager::new(
            twitch_oauth(&self.config.endpoints, &self.config.client_id),
            Arc::clone(&self.creds),
        ));
        TwitchChat::new(
            manager,
            self.helix(),
            self.config.clone(),
            Arc::clone(&self.bus),
            tracker.clone(),
            lifecycle.clone(),
        )
        .start()
    }

    async fn open(&self) -> (Arc<dyn ChatPlatform>, Arc<TwitchIntegrationBundle>) {
        let session = self.assembly.open_session().await.unwrap();
        let platform = session.chat_platform();
        let bundle = session
            .into_bundle()
            .expect("the stored credentials yield a bundle");
        (platform, bundle)
    }

    fn helix(&self) -> Gateway {
        helix_gateway(
            &self.config.endpoints,
            Arc::new(TokenBucketRateLimiter::new(
                HELIX_BUDGET_CAPACITY,
                HELIX_BUDGET_WINDOW,
            )),
            Arc::clone(&self.bus),
        )
        .unwrap()
    }

    async fn next_event_of(&mut self, kind: &str) -> Event {
        timeout(DEADLINE, async {
            loop {
                let event = self.events.recv().await.expect("bus open");
                if event.kind == kind {
                    return event;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("forge published no `{kind}` in time"))
    }
}

async fn chat_subscription_recorded(fake: &FakeTwitch) {
    fake.wait_for("forge's chat subscription", DEADLINE, |ledger| {
        ledger
            .subscriptions
            .iter()
            .any(|s| s.subscription_type == CHAT_SUBSCRIPTION)
            .then_some(())
    })
    .await
    .unwrap();
}
async fn next_platform_event(events: &mut EventSubscription) -> Event {
    timeout(DEADLINE, events.recv())
        .await
        .expect("the platform published nothing in time")
        .expect("the platform event stream must stay open")
}

async fn chat_reaches_connected(bundle: &TwitchIntegrationBundle) {
    let mut states = bundle.chat_session_changes();
    let reached = timeout(
        DEADLINE,
        states.wait_for(|state| state == ChatSessionState::Connected),
    )
    .await
    .expect("the platform never reported Connected");
    assert!(reached, "the bundle outlives the wait");
}

async fn sole_live_session_subscribed_to(fake: &FakeTwitch, types: &[&str]) {
    fake.wait_for(
        "exactly one live eventsub session holding forge's subscriptions",
        DEADLINE,
        |ledger| {
            let live: Vec<_> = ledger.live_sessions().collect();
            let [session] = live.as_slice() else {
                return None;
            };
            types
                .iter()
                .all(|subscription_type| {
                    ledger.subscriptions.iter().any(|subscription| {
                        subscription.session_id == session.id
                            && subscription.subscription_type == *subscription_type
                    })
                })
                .then_some(())
        },
    )
    .await
    .unwrap();
}

fn follow_event(account: &TwitchAccount) -> serde_json::Value {
    serde_json::json!({
        "user_id": "200000042",
        "user_login": "alice",
        "user_name": "alice",
        "broadcaster_user_id": account.user_id,
        "broadcaster_user_login": account.login,
        "broadcaster_user_name": account.login,
        "followed_at": "2026-10-07T12:00:00Z",
    })
}

fn twitch_oauth(endpoints: &PlatformEndpoints, client_id: &str) -> TwitchOAuthClient {
    TwitchOAuthClient::new(
        twitch_oauth_gateway(
            endpoints,
            Arc::new(TokenBucketRateLimiter::new(
                TWITCH_OAUTH_BUDGET_CAPACITY,
                TWITCH_OAUTH_BUDGET_WINDOW,
            )),
        )
        .unwrap(),
        client_id.to_owned(),
    )
}

const NEVER_ISSUED: &str = "a-token-the-fake-never-issued";

async fn start_fake(account: &TwitchAccount) -> FakeTwitch {
    FakeTwitch::start(FakeTwitchConfig::for_account(account))
        .await
        .unwrap()
}

mod overrides {
    use super::*;

    #[rstest]
    #[case::api(TWITCH_API, FakeTwitch::api_base_url as fn(&FakeTwitch) -> &str)]
    #[case::eventsub(TWITCH_EVENTSUB_SOCKET, FakeTwitch::eventsub_ws_url as fn(&FakeTwitch) -> &str)]
    #[tokio::test]
    async fn pass_forge_validation(
        #[case] surface: forge_platform_core::EndpointSurface,
        #[case] fake_url: fn(&FakeTwitch) -> &str,
    ) {
        let fake = start_fake(&TwitchAccount::default()).await;
        let endpoints = support::endpoints_from(&fake.endpoint_overrides());

        assert_eq!(endpoints.base_url(surface), fake_url(&fake));
    }
}

mod chat_session {
    use super::*;

    async fn decoded_chat(viewer: &Viewer) -> (Event, String) {
        let account = TwitchAccount::default();
        let fake = start_fake(&account).await;
        let mut forge = Forge::against(&fake, &account, &account.access_token).await;
        let _chat = forge.start_chat(&TwitchLifecycle::new(), &SubscriptionTracker::default());
        chat_subscription_recorded(&fake).await;

        let message_id = fake
            .inject_chat_message(viewer, &format!("!ping from {}", viewer.login))
            .await
            .unwrap();

        (forge.next_event_of(CHAT_MESSAGE_KIND).await, message_id)
    }

    #[tokio::test]
    async fn decodes_injected_message() {
        let account = TwitchAccount::default();
        let viewer = Viewer::new("200000001", "everyone_viewer");

        let (event, message_id) = decoded_chat(&viewer).await;

        let chat: ChatPayload =
            serde_json::from_value(event.payload[ChatPayload::KEY].clone()).unwrap();
        assert_eq!(
            (
                event.payload["user"]["login"].as_str(),
                event.payload["user"]["id"].as_str(),
                event.payload["message"].as_str(),
                event.payload["channel"].as_str(),
                chat.platform_msg_id,
            ),
            (
                Some("everyone_viewer"),
                Some("200000001"),
                Some("!ping from everyone_viewer"),
                Some(account.login.as_str()),
                message_id,
            )
        );
    }

    #[rstest]
    #[case::none(Viewer::new("200000001", "everyone_viewer"), vec![])]
    #[case::subscriber(
        Viewer::new("200000002", "sub_viewer").with_badge(ViewerBadge::Subscriber { months: 3 }),
        vec![UserBadge::Subscriber { months: 3 }],
    )]
    #[case::vip(
        Viewer::new("200000003", "vip_viewer").with_badge(ViewerBadge::Vip),
        vec![UserBadge::Vip],
    )]
    #[case::moderator(
        Viewer::new("200000004", "mod_viewer")
            .with_badge(ViewerBadge::Subscriber { months: 12 })
            .with_badge(ViewerBadge::Moderator),
        vec![UserBadge::Subscriber { months: 12 }, UserBadge::Moderator],
    )]
    #[case::broadcaster(
        Viewer::new(TwitchAccount::default().user_id, TwitchAccount::default().login)
            .with_badge(ViewerBadge::Broadcaster),
        vec![UserBadge::Broadcaster],
    )]
    #[tokio::test]
    async fn decodes_injected_badges(#[case] viewer: Viewer, #[case] expected: Vec<UserBadge>) {
        let (event, _) = decoded_chat(&viewer).await;

        let chat: ChatPayload =
            serde_json::from_value(event.payload[ChatPayload::KEY].clone()).unwrap();
        assert_eq!(chat.badges, expected);
    }

    #[tokio::test]
    async fn keeps_receiving_chat_after_injected_reconnect() {
        let account = TwitchAccount::default();
        let fake = start_fake(&account).await;
        let mut forge = Forge::against(&fake, &account, &account.access_token).await;
        let _chat = forge.start_chat(&TwitchLifecycle::new(), &SubscriptionTracker::default());
        chat_subscription_recorded(&fake).await;

        fake.inject_session_reconnect().await.unwrap();
        fake.wait_for("forge to open the reconnect session", DEADLINE, |ledger| {
            ledger
                .live_sessions()
                .find(|session| session.reconnected_from.is_some())
                .map(|_| ())
        })
        .await
        .unwrap();
        fake.inject_chat_message(&Viewer::new("200000042", "alice"), "after reconnect")
            .await
            .unwrap();

        let event = forge.next_event_of(CHAT_MESSAGE_KIND).await;
        assert_eq!(event.payload["message"], "after reconnect");
    }
}

mod refused_bearer {
    use super::*;

    async fn refused_start() -> (FakeTwitch, Event) {
        let account = TwitchAccount::default();
        let fake = start_fake(&account).await;
        let mut forge = Forge::against(&fake, &account, NEVER_ISSUED).await;

        let _chat = forge.start_chat(&TwitchLifecycle::new(), &SubscriptionTracker::default());

        let event = forge.next_event_of("platform.reauth_required").await;
        (fake, event)
    }

    #[tokio::test]
    async fn publishes_reauth_required() {
        let (_fake, event) = refused_start().await;

        assert_eq!(event.payload["platform_id"], "twitch");
    }

    #[tokio::test]
    async fn creates_no_subscription() {
        let (fake, _event) = refused_start().await;

        assert!(fake.ledger().subscriptions.is_empty());
    }

    #[tokio::test]
    async fn answers_every_request_unauthorized() {
        let (fake, _event) = refused_start().await;

        let ledger = fake.ledger();
        assert!(
            !ledger.requests.is_empty()
                && ledger.requests.iter().all(|request| request.credentials
                    == CredentialCheck::WrongBearer
                    && request.status == http_status::UNAUTHORIZED),
            "{:?}",
            ledger.requests
        );
    }
}

mod boot {
    use super::*;

    async fn boot_ledger() -> forge_emulator::fakes::twitch::Ledger {
        let account = TwitchAccount::default();
        let fake = start_fake(&account).await;
        let forge = Forge::against(&fake, &account, &account.access_token).await;
        let (platform, _bundle) = forge.open().await;
        platform.connect().await.unwrap();

        let boot_paths = [
            "/helix/eventsub/subscriptions",
            "/helix/users",
            "/helix/streams",
            "/helix/polls",
            "/helix/predictions",
        ];
        fake.wait_for("forge's boot-time Helix calls", DEADLINE, |ledger| {
            boot_paths
                .iter()
                .all(|path| ledger.requests.iter().any(|request| request.path == *path))
                .then(|| ledger.clone())
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn calls_only_modeled_endpoints() {
        let ledger = boot_ledger().await;

        let unexpected: Vec<_> = ledger
            .unexpected_requests()
            .map(|request| format!("{} {}", request.method, request.path))
            .collect();
        assert!(
            unexpected.is_empty(),
            "unmodeled boot calls: {unexpected:?}"
        );
    }

    #[tokio::test]
    async fn gets_no_call_refused() {
        let ledger = boot_ledger().await;

        let failed: Vec<_> = ledger
            .requests
            .iter()
            .filter(|request| request.status >= 300)
            .map(|request| format!("{} {} -> {}", request.method, request.path, request.status))
            .collect();
        assert!(failed.is_empty(), "refused boot calls: {failed:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn racing_reconnect_delivers_each_event_once() {
        let account = TwitchAccount::default();
        let fake = FakeTwitch::start(FakeTwitchConfig::for_account(&account))
            .await
            .unwrap();
        let forge = Forge::against(&fake, &account, &account.access_token).await;
        let (platform, bundle) = forge.open().await;
        let mut events = platform.events();

        let boot = tokio::spawn({
            let platform = Arc::clone(&platform);
            async move { platform.connect().await }
        });
        let reconnect = tokio::spawn({
            let bundle = Arc::clone(&bundle);
            async move { bundle.reconnect().await }
        });
        boot.await.unwrap().unwrap();
        assert_eq!(reconnect.await.unwrap(), Ok(()));
        chat_reaches_connected(&bundle).await;
        sole_live_session_subscribed_to(&fake, &[CHAT_SUBSCRIPTION, FOLLOW_SUBSCRIPTION]).await;

        let alice = Viewer::new("200000042", "alice");
        fake.inject_chat_message(&alice, "once").await.unwrap();
        let follow_reach = fake
            .inject_notification(FOLLOW_SUBSCRIPTION, follow_event(&account))
            .await
            .unwrap();
        fake.inject_chat_message(&alice, "marker").await.unwrap();

        let (mut chats, mut follows) = (0, 0);
        loop {
            let event = next_platform_event(&mut events).await;
            match event.kind.as_str() {
                CHAT_MESSAGE_KIND if event.payload["message"] == "marker" => break,
                CHAT_MESSAGE_KIND => chats += 1,
                FOLLOW_KIND => follows += 1,
                _ => {}
            }
        }
        assert_eq!(
            (follow_reach, chats, follows),
            (1, 1, 1),
            "(sockets the follow reached, chat deliveries, follow deliveries)"
        );
    }
}

mod chat_send {
    use super::*;

    async fn sent_pong() -> (forge_emulator::fakes::twitch::Ledger, String) {
        let account = TwitchAccount::default();
        let fake = start_fake(&account).await;
        let forge = Forge::against(&fake, &account, &account.access_token).await;
        let transport = HelixHttpTransport::new(
            forge.helix(),
            account.client_id.clone(),
            Arc::new(FixedTokenSource(OAuthToken::new(
                account.access_token.clone(),
            ))),
        );

        let sent = send_chat(&transport, &account.user_id, &account.user_id, "pong")
            .await
            .unwrap();

        (fake.ledger(), sent.0)
    }

    fn chat_request(
        ledger: &forge_emulator::fakes::twitch::Ledger,
    ) -> &forge_emulator::fakes::twitch::RecordedRequest {
        ledger
            .requests
            .iter()
            .find(|request| request.path == "/helix/chat/messages")
            .expect("chat send recorded")
    }

    #[tokio::test]
    async fn posts_message_body() {
        let (ledger, _sent) = sent_pong().await;

        assert_eq!(
            chat_request(&ledger).body.as_ref().unwrap()["message"],
            "pong"
        );
    }

    #[tokio::test]
    async fn returns_issued_message_id() {
        let (ledger, sent) = sent_pong().await;

        assert_eq!(
            chat_request(&ledger).response["data"][0]["message_id"],
            sent.as_str()
        );
    }

    async fn refused_send_failure() -> Event {
        let account = TwitchAccount::default();
        let fake = start_fake(&account).await;
        let mut forge = Forge::against(&fake, &account, NEVER_ISSUED).await;
        let platform = forge.assembly.open_session().await.unwrap().chat_platform();

        platform
            .send_message(&account.login, "pong")
            .await
            .unwrap_err();

        forge.next_event_of("request.fail").await
    }

    #[tokio::test]
    async fn refusal_publishes_request_fail_for_chat_endpoint() {
        let failure = refused_send_failure().await;

        assert_eq!(failure.payload["endpoint"], "/helix/chat/messages");
    }

    #[tokio::test]
    async fn refusal_keeps_token_out_of_request_fail() {
        let failure = refused_send_failure().await;

        assert!(
            !failure.payload.to_string().contains(NEVER_ISSUED),
            "token leaked into request.fail: {}",
            failure.payload
        );
    }
}

mod shutdown {
    use super::*;

    async fn shut_down_bundle() -> (FakeTwitch, EventSubscription) {
        let account = TwitchAccount::default();
        let fake = start_fake(&account).await;
        let forge = Forge::against(&fake, &account, &account.access_token).await;
        let (platform, bundle) = forge.open().await;
        let events = platform.events();
        platform.connect().await.unwrap();
        chat_reaches_connected(&bundle).await;
        sole_live_session_subscribed_to(&fake, &[CHAT_SUBSCRIPTION]).await;

        bundle.shutdown().await;

        (fake, events)
    }

    #[tokio::test]
    async fn publishes_final_disconnected_change() {
        let (_fake, mut events) = shut_down_bundle().await;

        loop {
            let event = next_platform_event(&mut events).await;
            if event.kind == PlatformConnectionChanged::KIND
                && event.payload["state"] == "disconnected"
            {
                break;
            }
        }
    }

    #[tokio::test]
    async fn closes_eventsub_session() {
        let (fake, _events) = shut_down_bundle().await;

        fake.wait_for("forge to close its eventsub session", DEADLINE, |ledger| {
            (ledger.live_sessions().count() == 0).then_some(())
        })
        .await
        .unwrap();
    }
}
