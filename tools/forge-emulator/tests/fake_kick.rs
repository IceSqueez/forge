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

#[tokio::test]
async fn overrides_cover_every_kick_surface_and_pass_forges_own_validation() {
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

#[tokio::test]
async fn forge_chat_looks_up_the_channel_then_dials_pusher_with_the_key_the_realtime_api_hands_out()
{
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
async fn chat_connection_answers_only_the_own_channel_when_pusher_is_an_accepted_provider() {
    let fake = start(FakeKickSetup::default()).await;
    let own = fake.config().user_id;
    let pusher = json!({ "capabilities": { "accepted_providers": [{ "provider": "pusher" }] } });
    let other = json!({ "capabilities": { "accepted_providers": [{ "provider": "centrifugo" }] } });
    for (channel_id, body, expected) in [
        (own + 1, pusher.clone(), http_status::NOT_FOUND),
        (own, other, http_status::BAD_REQUEST),
        (own, json!({}), http_status::BAD_REQUEST),
        (own, pusher, http_status::OK),
    ] {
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
        assert_eq!(status.as_u16(), expected, "{channel_id} {body}");
    }
}

#[tokio::test]
async fn injected_chat_message_reaches_forge_as_a_kick_chat_message() {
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
async fn pushed_event_without_a_joined_connection_is_refused() {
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
async fn closed_forge_connection_no_longer_counts_as_joined() {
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

#[tokio::test]
async fn foreign_app_key_is_answered_with_pusher_error_4001() {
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
async fn ping_is_answered_with_pong() {
    let fake = start(FakeKickSetup::default()).await;
    let mut socket = raw_socket(&fake, PUSHER_APP_KEY).await;
    let greeting = next_frame(&mut socket).await.unwrap();
    send_frame(&mut socket, json!({ "event": "pusher:ping", "data": {} })).await;
    let reply = next_frame(&mut socket).await.unwrap();
    assert_eq!(
        (&greeting["event"], &reply["event"]),
        (
            &json!("pusher:connection_established"),
            &json!("pusher:pong")
        )
    );
}

#[tokio::test]
async fn subscribe_is_acknowledged_on_the_subscribed_channel() {
    let fake = start(FakeKickSetup::default()).await;
    let channel = fake.chat_channel();
    let mut socket = raw_socket(&fake, PUSHER_APP_KEY).await;
    next_frame(&mut socket).await.unwrap();
    send_frame(
        &mut socket,
        json!({ "event": "pusher:subscribe", "data": { "channel": channel } }),
    )
    .await;
    let ack = next_frame(&mut socket).await.unwrap();
    assert_eq!(
        (&ack["event"], &ack["channel"]),
        (
            &json!("pusher_internal:subscription_succeeded"),
            &json!(channel)
        )
    );
}

#[tokio::test]
async fn unsubscribed_connection_stops_receiving_chatroom_events() {
    let fake = start(FakeKickSetup::default()).await;
    let channel = fake.chat_channel();
    let mut socket = raw_socket(&fake, PUSHER_APP_KEY).await;
    next_frame(&mut socket).await.unwrap();
    send_frame(
        &mut socket,
        json!({ "event": "pusher:subscribe", "data": { "channel": channel } }),
    )
    .await;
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

#[tokio::test]
async fn forge_send_posts_the_message_as_the_broadcaster() {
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

#[tokio::test]
async fn public_api_without_the_current_token_is_unauthorized() {
    let fake = start(FakeKickSetup::default()).await;
    let url = format!("{}/public/v1/channels", fake.http_base());
    for (authorization, expected) in [
        (None, KickCredentialCheck::MissingBearer),
        (Some("Bearer stale-token"), KickCredentialCheck::WrongBearer),
    ] {
        let mut request = reqwest::Client::new().get(&url);
        if let Some(value) = authorization {
            request = request.header("authorization", value);
        }
        let status = request.send().await.unwrap().status();
        let ledger = fake.ledger();
        assert_eq!(
            (status.as_u16(), last_request(&ledger).credentials),
            (http_status::UNAUTHORIZED, expected),
            "{authorization:?}"
        );
    }
}

#[tokio::test]
async fn malformed_send_bodies_are_refused_with_400() {
    let fake = start(FakeKickSetup::default()).await;
    let account = KickAccount::default();
    let url = format!("{}/public/v1/chat", fake.http_base());
    for body in [
        json!({ "content": "", "type": "bot" }),
        json!({ "content": "hi" }),
        json!({ "content": "hi", "type": "user" }),
        json!({ "content": "hi", "type": "user", "broadcaster_user_id": 1 }),
    ] {
        let status = reqwest::Client::new()
            .post(&url)
            .bearer_auth(&account.access_token)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status.as_u16(), http_status::BAD_REQUEST, "{body}");
    }
}

#[tokio::test]
async fn forge_delete_message_is_answered_with_no_content() {
    let fake = start(FakeKickSetup::default()).await;
    let deleted = KickSendChat::new(api(&fake))
        .delete("msg-1", &KickAccount::default().access_token)
        .await;
    assert!(deleted.is_ok(), "{deleted:?}");
}

#[tokio::test]
async fn forge_channel_read_follows_the_stream_state() {
    let fake = start(FakeKickSetup {
        stream_title: "marathon".to_owned(),
        viewer_count: 31,
        ..FakeKickSetup::default()
    })
    .await;
    let channel = KickChannel::new(api(&fake));
    let token = KickAccount::default().access_token;
    let offline = channel.get_channel(&token).await.unwrap();
    fake.set_live(true);
    let live = channel.get_channel(&token).await.unwrap();
    assert_eq!(
        (
            (offline.is_live, offline.viewer_count),
            (live.is_live, live.viewer_count, live.stream_title.as_str()),
        ),
        ((false, 0), (true, 31, "marathon"))
    );
}

#[tokio::test]
async fn channel_read_for_a_foreign_slug_finds_no_channel() {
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

#[tokio::test]
async fn channel_info_for_an_unknown_slug_is_not_found() {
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

#[tokio::test]
async fn forge_redemption_poll_finds_nothing_pending() {
    let fake = start(FakeKickSetup::default()).await;
    let pending = KickRewards::new(api(&fake))
        .list_pending_redemptions(&KickAccount::default().access_token)
        .await
        .unwrap();
    assert!(pending.is_empty());
}

#[tokio::test]
async fn accepted_refresh_hands_forge_the_token_the_fake_now_accepts() {
    let fake = start(FakeKickSetup::default()).await;
    let manager = manager(&fake, &KickAccount::default().client_secret).await;
    let token = manager.get_valid_access_token().await.unwrap();
    assert_ne!(token, KickAccount::default().access_token);
    assert_eq!(token, fake.access_token());
}

#[tokio::test]
async fn token_retired_by_a_refresh_is_unauthorized() {
    let fake = start(FakeKickSetup::default()).await;
    let manager = manager(&fake, &KickAccount::default().client_secret).await;
    manager.get_valid_access_token().await.unwrap();
    let account = KickAccount::default();
    let sent = KickSendChat::new(api(&fake))
        .send(
            "hi",
            &account.access_token,
            ChatAuthor::Broadcaster {
                user_id: account.user_id,
            },
            None,
        )
        .await;
    assert!(
        matches!(
            sent.as_ref().map_err(ChatSendFailure::cause),
            Err(PlatformError::Auth { .. })
        ),
        "{sent:?}"
    );
}

#[tokio::test]
async fn refused_refresh_requires_reauthentication() {
    let account = KickAccount::default();
    for (refresh, client_secret) in [
        (RefreshAnswer::Reject, account.client_secret.as_str()),
        (RefreshAnswer::Accept, "not-the-client-secret"),
    ] {
        let fake = start(FakeKickSetup {
            refresh,
            ..FakeKickSetup::default()
        })
        .await;
        let manager = manager(&fake, client_secret).await;
        let refreshed = manager.get_valid_access_token().await;
        let ledger = fake.ledger();
        assert!(
            matches!(refreshed, Err(PlatformError::ReauthRequired { .. })),
            "{refresh:?}: {refreshed:?}"
        );
        assert_eq!(
            (last_request(&ledger).surface, last_request(&ledger).status),
            (KickSurface::OAuth, http_status::BAD_REQUEST),
            "{refresh:?}"
        );
    }
}

#[tokio::test]
async fn refresh_token_spent_by_a_rotation_is_refused() {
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

#[tokio::test]
async fn unmodeled_routes_are_recorded_as_unexpected_404s() {
    let fake = start(FakeKickSetup::default()).await;
    let token = KickAccount::default().access_token;
    let client = reqwest::Client::new();
    let base = fake.http_base();
    for (method, path, surface) in [
        ("GET", "/public/v1/users", KickSurface::PublicApi),
        ("POST", "/public/v1/moderation/bans", KickSurface::PublicApi),
        (
            "GET",
            "/api/v2/channels/forge_emulator/messages",
            KickSurface::ChannelApi,
        ),
        (
            "GET",
            "/api/v1/realtime/channels/1/chat/connection",
            KickSurface::RealtimeApi,
        ),
        ("GET", "/oauth/token", KickSurface::OAuth),
        ("GET", "/elsewhere", KickSurface::Unknown),
    ] {
        let status = client
            .request(method.parse().unwrap(), format!("{base}{path}"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .status();
        let ledger = fake.ledger();
        let recorded = last_request(&ledger);
        assert_eq!(
            (status.as_u16(), recorded.modeled, recorded.surface),
            (http_status::NOT_FOUND, false, surface),
            "{method} {path}"
        );
    }
}

#[test]
fn debug_output_never_carries_kick_secrets() {
    let account = KickAccount::default();
    let config = FakeKickConfig::default();
    let rendered = format!("{account:?} {config:?}");
    for secret in [
        &account.access_token,
        &account.refresh_token,
        &account.client_secret,
    ] {
        assert!(!rendered.contains(secret.as_str()), "{rendered}");
    }
}
