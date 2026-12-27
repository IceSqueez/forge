use forge_platform_kick::vocabulary::event_kinds as kick_kinds;
use std::sync::Arc;
use std::time::Duration;

use forge_emulator::EmulatorError;
use forge_emulator::fakes::kick::{
    FakeKick, FakeKickConfig, FakeKickSetup, KickChatter, KickCredentialCheck, KickLedger,
    KickSurface, PUSHER_APP_KEY, RefreshAnswer,
};
use forge_emulator::fixture::KickAccount;
use forge_events::{ChatReceiveHealthChanged, Event, TypedEvent};
use forge_net::{Gateway, RateLimiter};
use forge_platform_core::{ChatSendFailure, EndpointSurface, PlatformEndpoints, PlatformError};
use forge_platform_kick::error::KickError;
use forge_platform_kick::{
    ChannelInfoFetcher, ChatAuthor, KickAuthBundle, KickChannel, KickChat, KickChatHandle,
    KickCredentialsManager, KickOAuthClient, KickRewards, KickSendChat, kick_api_gateway,
    kick_channel_info_gateway, kick_oauth_gateway,
};
use futures_util::{SinkExt, StreamExt};
use rstest::rstest;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::support;
use support::http_status;

use forge_storage::test_support::MemoryCredentials;
use support::endpoints_from;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const WAIT: Duration = Duration::from_secs(30);
const FOREIGN_SLUG: &str = "someone_else";

async fn start(setup: FakeKickSetup) -> FakeKick {
    FakeKick::start(FakeKickConfig::for_account(&KickAccount::default(), &setup))
        .await
        .unwrap()
}

fn endpoints(fake: &FakeKick) -> PlatformEndpoints {
    endpoints_from(&fake.endpoint_overrides())
}

fn limiter() -> Arc<dyn RateLimiter> {
    Arc::new(forge_net::test_support::RecordingRateLimiter::granting())
}

fn api(fake: &FakeKick) -> Gateway {
    kick_api_gateway(
        &endpoints(fake),
        limiter(),
        Arc::new(forge_events::test_support::NullPublisher),
    )
    .unwrap()
}

fn channel_info(fake: &FakeKick) -> Arc<ChannelInfoFetcher> {
    Arc::new(ChannelInfoFetcher::new(
        kick_channel_info_gateway(
            &endpoints(fake),
            limiter(),
            Arc::new(forge_events::test_support::NullPublisher),
        )
        .unwrap(),
    ))
}

async fn join_chat(fake: &FakeKick) -> (KickChatHandle, mpsc::Receiver<Event>) {
    let (event_tx, event_rx) = mpsc::channel(16);
    let handle = KickChat::new(
        &endpoints(fake),
        fake.config().username.clone(),
        fake.config().user_id,
        channel_info(fake),
        support::kick_realtime(&endpoints(fake)),
        forge_platform_kick::chat::PusherTiming::default(),
    )
    .connect(event_tx)
    .await
    .unwrap();
    let channel = fake.chat_channel();
    fake.wait_for("forge to join the chatroom", WAIT, |ledger| {
        ledger.joined(&channel)
    })
    .await
    .unwrap();
    (handle, event_rx)
}

async fn manager(fake: &FakeKick, client_secret: &str) -> KickCredentialsManager {
    let account = KickAccount::default();
    let oauth = KickOAuthClient::new(
        &endpoints(fake),
        kick_oauth_gateway(&endpoints(fake), limiter()).unwrap(),
        account.client_id.clone(),
        forge_types::Secret::new(client_secret),
    );
    let manager =
        KickCredentialsManager::new(Arc::new(MemoryCredentials::default()), oauth, api(fake));
    manager
        .save_from_bundle(KickAuthBundle {
            access_token: forge_types::OAuthToken::new(account.access_token),
            refresh_token: forge_types::OAuthToken::new(account.refresh_token),
            user_id: account.user_id,
            username: account.username,
            client_id: account.client_id,
            expires_at: OffsetDateTime::UNIX_EPOCH,
        })
        .await
        .unwrap();
    manager
}

async fn raw_socket(fake: &FakeKick, app_key: &str) -> Socket {
    let base = fake
        .url_for(forge_platform_kick::endpoint_surfaces::KICK_CHAT_SOCKET)
        .unwrap();
    tokio_tungstenite::connect_async(format!("{base}/{app_key}?protocol=7"))
        .await
        .unwrap()
        .0
}

async fn next_frame(socket: &mut Socket) -> Option<Value> {
    loop {
        match timeout(WAIT, socket.next()).await.ok()?? {
            Ok(Message::Text(text)) => return serde_json::from_str(text.as_str()).ok(),
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

async fn send_frame(socket: &mut Socket, frame: Value) {
    socket
        .send(Message::Text(frame.to_string().into()))
        .await
        .unwrap();
}

fn last_request(ledger: &KickLedger) -> &forge_emulator::fakes::kick::KickRequest {
    ledger.requests.last().unwrap()
}

async fn send_as_broadcaster(fake: &FakeKick, token: &str) -> Result<(), ChatSendFailure> {
    let account = KickAccount::default();
    KickSendChat::new(api(fake))
        .send(
            "hi",
            token,
            ChatAuthor::Broadcaster {
                user_id: account.user_id,
            },
            None,
        )
        .await
        .map(|_| ())
}

async fn subscribed_socket(fake: &FakeKick) -> Socket {
    let mut socket = raw_socket(fake, PUSHER_APP_KEY).await;
    next_frame(&mut socket).await.unwrap();
    send_frame(
        &mut socket,
        json!({ "event": "pusher:subscribe", "data": { "channel": fake.chat_channel() } }),
    )
    .await;
    socket
}

mod overrides {
    use super::*;

    #[tokio::test]
    async fn cover_every_surface() {
        let fake = start(FakeKickSetup::default()).await;

        let resolved = endpoints(&fake);

        let overridden: Vec<EndpointSurface> = resolved.overridden().map(|(s, _)| s).collect();
        assert_eq!(
            overridden,
            vec![
                forge_platform_kick::endpoint_surfaces::KICK_PUBLIC_API,
                forge_platform_kick::endpoint_surfaces::KICK_CHANNEL_API,
                forge_platform_kick::endpoint_surfaces::KICK_REALTIME_API,
                forge_platform_kick::endpoint_surfaces::KICK_CHAT_SOCKET,
                forge_platform_kick::endpoint_surfaces::KICK_OAUTH,
            ]
        );
    }
}

mod forge_chat {
    use super::*;

    #[tokio::test]
    async fn dials_pusher_with_realtime_key_after_channel_lookup() {
        let fake = start(FakeKickSetup::default()).await;

        let (handle, _events) = join_chat(&fake).await;

        let ledger = fake.ledger();
        handle.shutdown();
        let routes: Vec<(KickSurface, &str, u16)> = ledger
            .requests
            .iter()
            .map(|request| (request.surface, request.path.as_str(), request.status))
            .collect();
        let realtime_route = format!(
            "/api/v1/realtime/channels/{}/chat/connection",
            fake.config().user_id
        );
        assert_eq!(
            (routes, ledger.sessions[0].app_key.as_str()),
            (
                vec![
                    (
                        KickSurface::ChannelApi,
                        "/api/v2/channels/forge_emulator",
                        http_status::OK
                    ),
                    (
                        KickSurface::RealtimeApi,
                        realtime_route.as_str(),
                        http_status::OK
                    ),
                ],
                PUSHER_APP_KEY
            )
        );
    }

    #[tokio::test]
    async fn receives_injected_message() {
        let fake = start(FakeKickSetup::default()).await;
        let (handle, mut events) = join_chat(&fake).await;
        let chatter = KickChatter {
            user_id: 200_000_042,
            username: "alice_kick".to_owned(),
        };

        let message_id = fake
            .inject_chat_message(&chatter, "!hello there")
            .await
            .unwrap();

        let event = timeout(WAIT, async {
            loop {
                let event = events.recv().await.unwrap();
                if event.kind != ChatReceiveHealthChanged::KIND {
                    break event;
                }
            }
        })
        .await
        .unwrap();
        handle.shutdown();
        assert_eq!(
            (
                event.kind.as_str(),
                &event.payload["message_id"],
                &event.payload["content"],
                &event.payload["sender"]["id"],
                &event.payload["sender"]["username"],
            ),
            (
                kick_kinds::CHAT_MESSAGE_SENT,
                &json!(message_id),
                &json!("!hello there"),
                &json!(200_000_042),
                &json!("alice_kick"),
            )
        );
    }

    #[tokio::test]
    async fn leaves_chatroom_on_shutdown() {
        let fake = start(FakeKickSetup::default()).await;
        let (handle, _events) = join_chat(&fake).await;

        handle.shutdown();

        let channel = fake.chat_channel();
        let left = fake
            .wait_for("the connection to close", WAIT, |ledger| {
                ledger.joined(&channel).is_none().then_some(())
            })
            .await;
        assert!(left.is_ok(), "{:?}", fake.ledger().sessions);
    }
}

mod realtime {
    use super::*;

    fn accepted_providers(provider: &str) -> Value {
        json!({ "capabilities": { "accepted_providers": [{ "provider": provider }] } })
    }

    #[rstest]
    #[case::foreign_channel(1, accepted_providers("pusher"), http_status::NOT_FOUND)]
    #[case::other_provider(0, accepted_providers("centrifugo"), http_status::BAD_REQUEST)]
    #[case::missing_capabilities(0, json!({}), http_status::BAD_REQUEST)]
    #[case::own_channel_with_pusher(0, accepted_providers("pusher"), http_status::OK)]
    #[tokio::test]
    async fn answers_chat_connection(
        #[case] channel_offset: u64,
        #[case] body: Value,
        #[case] expected: u16,
    ) {
        let fake = start(FakeKickSetup::default()).await;
        let channel_id = fake.config().user_id + channel_offset;

        let status = reqwest::Client::new()
            .post(format!(
                "{}/api/v1/realtime/channels/{channel_id}/chat/connection",
                fake.http_base()
            ))
            .json(&body)
            .send()
            .await
            .unwrap()
            .status();

        assert_eq!(status.as_u16(), expected);
    }
}

mod pusher {
    use super::*;

    #[tokio::test]
    async fn refuses_push_without_joined_connection() {
        let fake = start(FakeKickSetup::default()).await;

        let refused = fake
            .push_event("App\\Events\\ChatMessageEvent", &json!({}))
            .await;

        assert!(
            matches!(&refused, Err(EmulatorError::KickChannelNotJoined { channel }) if *channel == fake.chat_channel()),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn refuses_foreign_app_key_with_error_4001() {
        let fake = start(FakeKickSetup::default()).await;
        let mut socket = raw_socket(&fake, "not-the-kick-key").await;

        let refusal = next_frame(&mut socket).await.unwrap();

        let data: Value = serde_json::from_str(refusal["data"].as_str().unwrap()).unwrap();
        assert_eq!(
            (&refusal["event"], &data["code"]),
            (&json!("pusher:error"), &json!(4001))
        );
    }

    #[tokio::test]
    async fn greets_on_connect() {
        let fake = start(FakeKickSetup::default()).await;
        let mut socket = raw_socket(&fake, PUSHER_APP_KEY).await;

        let greeting = next_frame(&mut socket).await.unwrap();

        assert_eq!(greeting["event"], "pusher:connection_established");
    }

    #[tokio::test]
    async fn answers_ping_with_pong() {
        let fake = start(FakeKickSetup::default()).await;
        let mut socket = raw_socket(&fake, PUSHER_APP_KEY).await;
        next_frame(&mut socket).await.unwrap();

        send_frame(&mut socket, json!({ "event": "pusher:ping", "data": {} })).await;

        let reply = next_frame(&mut socket).await.unwrap();
        assert_eq!(reply["event"], "pusher:pong");
    }

    #[tokio::test]
    async fn acknowledges_subscribe_on_channel() {
        let fake = start(FakeKickSetup::default()).await;

        let mut socket = subscribed_socket(&fake).await;

        let ack = next_frame(&mut socket).await.unwrap();
        assert_eq!(
            (&ack["event"], &ack["channel"]),
            (
                &json!("pusher_internal:subscription_succeeded"),
                &json!(fake.chat_channel())
            )
        );
    }

    #[tokio::test]
    async fn stops_chatroom_events_after_unsubscribe() {
        let fake = start(FakeKickSetup::default()).await;
        let channel = fake.chat_channel();
        let mut socket = subscribed_socket(&fake).await;
        next_frame(&mut socket).await.unwrap();

        send_frame(
            &mut socket,
            json!({ "event": "pusher:unsubscribe", "data": { "channel": channel } }),
        )
        .await;

        fake.wait_for("the unsubscribe", WAIT, |ledger| {
            ledger.joined(&channel).is_none().then_some(())
        })
        .await
        .unwrap();
        let pushed = fake
            .push_event("App\\Events\\ChatMessageEvent", &json!({}))
            .await;
        assert!(
            matches!(pushed, Err(EmulatorError::KickChannelNotJoined { .. })),
            "{pushed:?}"
        );
    }
}

mod public_api {
    use super::*;

    #[rstest]
    #[case::missing_bearer(None, KickCredentialCheck::MissingBearer)]
    #[case::wrong_bearer(Some("Bearer stale-token"), KickCredentialCheck::WrongBearer)]
    #[tokio::test]
    async fn refuses_stale_token(
        #[case] authorization: Option<&str>,
        #[case] expected: KickCredentialCheck,
    ) {
        let fake = start(FakeKickSetup::default()).await;
        let mut request =
            reqwest::Client::new().get(format!("{}/public/v1/channels", fake.http_base()));
        if let Some(value) = authorization {
            request = request.header("authorization", value);
        }

        let status = request.send().await.unwrap().status();

        let ledger = fake.ledger();
        assert_eq!(
            (status.as_u16(), last_request(&ledger).credentials),
            (http_status::UNAUTHORIZED, expected)
        );
    }
}

mod send {
    use super::*;

    #[tokio::test]
    async fn posts_message_as_broadcaster() {
        let fake = start(FakeKickSetup::default()).await;
        let account = KickAccount::default();

        KickSendChat::new(api(&fake))
            .send(
                "hi chat",
                &account.access_token,
                ChatAuthor::Broadcaster {
                    user_id: account.user_id,
                },
                None,
            )
            .await
            .unwrap();

        let ledger = fake.ledger();
        let request = last_request(&ledger);
        assert_eq!(
            (request.credentials, request.body.clone()),
            (
                KickCredentialCheck::Accepted,
                Some(
                    json!({ "content": "hi chat", "type": "user", "broadcaster_user_id": account.user_id })
                )
            )
        );
    }

    #[rstest]
    #[case::empty_bot_message(json!({ "content": "", "type": "bot" }))]
    #[case::missing_type(json!({ "content": "hi" }))]
    #[case::user_without_broadcaster(json!({ "content": "hi", "type": "user" }))]
    #[case::foreign_broadcaster(json!({ "content": "hi", "type": "user", "broadcaster_user_id": 1 }))]
    #[tokio::test]
    async fn refuses_malformed_body(#[case] body: Value) {
        let fake = start(FakeKickSetup::default()).await;

        let status = reqwest::Client::new()
            .post(format!("{}/public/v1/chat", fake.http_base()))
            .bearer_auth(&KickAccount::default().access_token)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status();

        assert_eq!(status.as_u16(), http_status::BAD_REQUEST);
    }

    #[tokio::test]
    async fn delete_answers_no_content() {
        let fake = start(FakeKickSetup::default()).await;

        let deleted = KickSendChat::new(api(&fake))
            .delete("msg-1", &KickAccount::default().access_token)
            .await;

        assert!(deleted.is_ok(), "{deleted:?}");
    }
}

mod channel {
    use super::*;

    async fn marathon_fake() -> FakeKick {
        start(FakeKickSetup {
            stream_title: "marathon".to_owned(),
            viewer_count: 31,
            ..FakeKickSetup::default()
        })
        .await
    }

    #[tokio::test]
    async fn reads_offline_state() {
        let fake = marathon_fake().await;

        let offline = KickChannel::new(api(&fake))
            .get_channel(&KickAccount::default().access_token)
            .await
            .unwrap();

        assert_eq!((offline.is_live, offline.viewer_count), (false, 0));
    }

    #[tokio::test]
    async fn reads_live_state() {
        let fake = marathon_fake().await;
        fake.set_live(true);

        let live = KickChannel::new(api(&fake))
            .get_channel(&KickAccount::default().access_token)
            .await
            .unwrap();

        assert_eq!(
            (live.is_live, live.viewer_count, live.stream_title.as_str()),
            (true, 31, "marathon")
        );
    }

    #[tokio::test]
    async fn finds_nothing_for_foreign_slug() {
        let fake = start(FakeKickSetup::default()).await;

        let read = KickChannel::new(api(&fake))
            .get_channel_by_slug(&KickAccount::default().access_token, FOREIGN_SLUG)
            .await;

        assert!(
            matches!(&read, Err(PlatformError::MalformedResponse { reason }) if reason.contains("no data")),
            "{:?}",
            read.as_ref().map(|snapshot| snapshot.slug.clone())
        );
    }
}

mod channel_info {
    use super::*;

    #[tokio::test]
    async fn answers_not_found_for_unknown_slug() {
        let fake = start(FakeKickSetup::default()).await;

        let fetched = channel_info(&fake).fetch(FOREIGN_SLUG).await;

        assert!(
            matches!(
                fetched,
                Err(KickError::Http {
                    status: http_status::NOT_FOUND,
                    ..
                })
            ),
            "{fetched:?}"
        );
    }
}

mod rewards {
    use super::*;

    #[tokio::test]
    async fn finds_no_pending_redemptions() {
        let fake = start(FakeKickSetup::default()).await;

        let pending = KickRewards::new(api(&fake))
            .list_pending_redemptions(&KickAccount::default().access_token)
            .await
            .unwrap();

        assert!(pending.is_empty());
    }
}

mod refresh {
    use super::*;

    async fn refused(refresh: RefreshAnswer, client_secret: &str) -> (FakeKick, PlatformError) {
        let fake = start(FakeKickSetup {
            refresh,
            ..FakeKickSetup::default()
        })
        .await;
        let refreshed = manager(&fake, client_secret)
            .await
            .get_valid_access_token()
            .await;
        (fake, refreshed.expect_err("refresh must be refused"))
    }

    #[tokio::test]
    async fn issues_accepted_token() {
        let fake = start(FakeKickSetup::default()).await;
        let manager = manager(&fake, &KickAccount::default().client_secret).await;

        let token = manager.get_valid_access_token().await.unwrap();

        assert!(
            token != KickAccount::default().access_token && token == fake.access_token(),
            "{token}"
        );
    }

    #[tokio::test]
    async fn retires_previous_access_token() {
        let fake = start(FakeKickSetup::default()).await;
        manager(&fake, &KickAccount::default().client_secret)
            .await
            .get_valid_access_token()
            .await
            .unwrap();

        let sent = send_as_broadcaster(&fake, &KickAccount::default().access_token).await;

        assert!(
            matches!(
                sent.as_ref().map_err(ChatSendFailure::cause),
                Err(PlatformError::Auth { .. })
            ),
            "{sent:?}"
        );
    }

    #[rstest]
    #[case::rejected(RefreshAnswer::Reject, KickAccount::default().client_secret)]
    #[case::wrong_client_secret(RefreshAnswer::Accept, "not-the-client-secret".to_owned())]
    #[tokio::test]
    async fn refusal_requires_reauthentication(
        #[case] refresh: RefreshAnswer,
        #[case] client_secret: String,
    ) {
        let (_fake, err) = refused(refresh, &client_secret).await;

        assert!(
            matches!(err, PlatformError::ReauthRequired { .. }),
            "{err:?}"
        );
    }

    #[rstest]
    #[case::rejected(RefreshAnswer::Reject, KickAccount::default().client_secret)]
    #[case::wrong_client_secret(RefreshAnswer::Accept, "not-the-client-secret".to_owned())]
    #[tokio::test]
    async fn refusal_answers_oauth_bad_request(
        #[case] refresh: RefreshAnswer,
        #[case] client_secret: String,
    ) {
        let (fake, _) = refused(refresh, &client_secret).await;

        let ledger = fake.ledger();
        assert_eq!(
            (last_request(&ledger).surface, last_request(&ledger).status),
            (KickSurface::OAuth, http_status::BAD_REQUEST)
        );
    }

    #[tokio::test]
    async fn refuses_spent_refresh_token() {
        let fake = start(FakeKickSetup::default()).await;
        let account = KickAccount::default();
        manager(&fake, &account.client_secret)
            .await
            .get_valid_access_token()
            .await
            .unwrap();

        let replayed = manager(&fake, &account.client_secret)
            .await
            .get_valid_access_token()
            .await;

        assert!(
            matches!(replayed, Err(PlatformError::ReauthRequired { .. })),
            "{replayed:?}"
        );
    }
}

mod unmodeled {
    use super::*;

    #[rstest]
    #[case::public_users("GET", "/public/v1/users", KickSurface::PublicApi)]
    #[case::public_bans("POST", "/public/v1/moderation/bans", KickSurface::PublicApi)]
    #[case::channel_messages(
        "GET",
        "/api/v2/channels/forge_emulator/messages",
        KickSurface::ChannelApi
    )]
    #[case::realtime_get(
        "GET",
        "/api/v1/realtime/channels/1/chat/connection",
        KickSurface::RealtimeApi
    )]
    #[case::oauth_get("GET", "/oauth/token", KickSurface::OAuth)]
    #[case::unknown_surface("GET", "/elsewhere", KickSurface::Unknown)]
    #[tokio::test]
    async fn records_unexpected_404(
        #[case] method: &str,
        #[case] path: &str,
        #[case] surface: KickSurface,
    ) {
        let fake = start(FakeKickSetup::default()).await;

        let status = reqwest::Client::new()
            .request(
                method.parse().unwrap(),
                format!("{}{path}", fake.http_base()),
            )
            .bearer_auth(&KickAccount::default().access_token)
            .send()
            .await
            .unwrap()
            .status();

        let ledger = fake.ledger();
        let recorded = last_request(&ledger);
        assert_eq!(
            (status.as_u16(), recorded.modeled, recorded.surface),
            (http_status::NOT_FOUND, false, surface)
        );
    }
}

mod config {
    use super::*;

    #[test]
    fn debug_omits_secrets() {
        let account = KickAccount::default();

        let rendered = format!("{:?}", FakeKickConfig::default());

        for secret in [
            &account.access_token,
            &account.refresh_token,
            &account.client_secret,
        ] {
            assert!(!rendered.contains(secret.as_str()), "{rendered}");
        }
    }
}
