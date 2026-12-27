#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]
use forge_types::OAuthToken;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::sync::Arc;

use forge_net::{Gateway, RateLimiter};
use forge_platform_core::{ChatPlatform, EndpointSurface, PlatformEndpoints};
use forge_platform_kick::chat::PusherTiming;
use forge_platform_kick::{
    BanNote, BanSubject, ChannelInfoFetcher, ChatAuthor, KickAuthBundle, KickCategories,
    KickChannel, KickChat, KickCredentialsManager, KickModeration, KickOAuthClient, KickPlatform,
    KickRewards, KickSendChat, PusherSettingsSource, kick_api_gateway, kick_channel_info_gateway,
    kick_oauth_gateway, kick_realtime_gateway,
};
use forge_storage::BanLedgerRepo;
use forge_storage::MockBanLedgerRepo;
use forge_storage::MockRealtimeConnectionRepo;
use forge_storage::test_support::MemoryCredentials;
use forge_test_support::HANG_GUARD;
use futures_util::StreamExt;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request, Response,
};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const STREAMER_USER_ID: u64 = 7;

const FAR_FUTURE_UNIX: i64 = 4_102_444_800;
const CHATROOM_ID: u64 = 4242;
const CHANNEL_ID: u64 = 77;
const OFFERED_APP_KEY: &str = "offeredkey123";

fn endpoints(overrides: &[(EndpointSurface, String)]) -> PlatformEndpoints {
    let table: BTreeMap<&'static str, String> = overrides
        .iter()
        .map(|(surface, url)| (surface.env_var(), url.clone()))
        .collect();
    PlatformEndpoints::resolve(
        forge_platform_kick::endpoint_surfaces::ENDPOINT_SURFACES,
        |variable| table.get(variable).map(OsString::from),
    )
    .unwrap()
}

fn limiter() -> Arc<dyn RateLimiter> {
    Arc::new(forge_net::test_support::RecordingRateLimiter::granting())
}

fn api(endpoints: &PlatformEndpoints) -> Gateway {
    kick_api_gateway(
        endpoints,
        limiter(),
        Arc::new(forge_events::test_support::NullPublisher),
    )
    .unwrap()
}

fn channel_info(endpoints: &PlatformEndpoints) -> Arc<ChannelInfoFetcher> {
    Arc::new(ChannelInfoFetcher::new(
        kick_channel_info_gateway(
            endpoints,
            limiter(),
            Arc::new(forge_events::test_support::NullPublisher),
        )
        .unwrap(),
    ))
}

fn realtime(endpoints: &PlatformEndpoints) -> Arc<PusherSettingsSource> {
    let mut store = MockRealtimeConnectionRepo::new();
    store.expect_get().returning(|_| Ok(None));
    store.expect_replace().returning(|_, _| Ok(()));
    Arc::new(PusherSettingsSource::new(
        kick_realtime_gateway(
            endpoints,
            limiter(),
            Arc::new(forge_events::test_support::NullPublisher),
        )
        .unwrap(),
        Arc::new(store),
    ))
}

fn manager(endpoints: &PlatformEndpoints) -> KickCredentialsManager {
    let oauth = KickOAuthClient::new(
        endpoints,
        kick_oauth_gateway(endpoints, limiter()).unwrap(),
        "client".to_owned(),
        forge_types::Secret::new("secret"),
    );
    KickCredentialsManager::new(
        Arc::new(MemoryCredentials::default()),
        oauth,
        api(endpoints),
    )
}

fn ban_ledger() -> Arc<dyn BanLedgerRepo> {
    let mut ledger = MockBanLedgerRepo::new();
    ledger.expect_get().returning(|_, _| Ok(None));
    ledger
        .expect_upsert()
        .returning(|entry, _| Ok(entry.clone()));
    Arc::new(ledger)
}

async fn received_routes(server: &MockServer) -> Vec<(String, String)> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .map(|request| (request.method.to_string(), request.url.path().to_owned()))
        .collect()
}

mod public_api {
    use super::*;

    #[tokio::test]
    async fn override_routes_every_rest_client() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({ "data": [] })),
            )
            .mount(&server)
            .await;
        let endpoints = endpoints(&[(
            forge_platform_kick::endpoint_surfaces::KICK_PUBLIC_API,
            format!("{}/public/v1", server.uri()),
        )]);

        let sender = KickSendChat::new(api(&endpoints));
        sender
            .send("hi", "tok", ChatAuthor::Broadcaster { user_id: 7 }, None)
            .await
            .ok();
        sender.delete("msg-1", "tok").await.ok();
        KickModeration::new(api(&endpoints), ban_ledger())
            .ban(
                BanSubject {
                    target_user_id: 9,
                    broadcaster_user_id: 7,
                },
                BanNote::default(),
                "tok",
            )
            .await
            .ok();
        KickChannel::new(api(&endpoints))
            .get_channel("tok")
            .await
            .ok();
        KickRewards::new(api(&endpoints))
            .delete("reward-1", "tok")
            .await
            .ok();
        KickCategories::new(api(&endpoints))
            .search("tok", "chess")
            .await
            .ok();

        let expected: Vec<(String, String)> = [
            ("POST", "/public/v1/chat"),
            ("DELETE", "/public/v1/chat/msg-1"),
            ("POST", "/public/v1/moderation/bans"),
            ("GET", "/public/v1/channels"),
            ("DELETE", "/public/v1/channels/rewards/reward-1"),
            ("GET", "/public/v1/categories"),
        ]
        .into_iter()
        .map(|(verb, route)| (verb.to_owned(), route.to_owned()))
        .collect();
        assert_eq!(received_routes(&server).await, expected);
    }
}

mod channel_api {
    use super::*;

    #[tokio::test]
    async fn override_routes_channel_info_fetch() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v2/channels/streamer"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                    "id": CHANNEL_ID,
                    "chatroom": { "id": CHATROOM_ID },
                    "livestream": { "viewer_count": 31 }
                })),
            )
            .mount(&server)
            .await;
        let endpoints = endpoints(&[(
            forge_platform_kick::endpoint_surfaces::KICK_CHANNEL_API,
            format!("{}/api/v2", server.uri()),
        )]);

        let info = channel_info(&endpoints).fetch("streamer").await.unwrap();

        assert_eq!(info.chatroom_id, CHATROOM_ID);
    }
}

mod oauth {
    use super::*;

    #[tokio::test]
    async fn override_routes_token_refresh() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                    "access_token": "fresh-access",
                    "refresh_token": "fresh-refresh",
                    "expires_in": 3600
                })),
            )
            .mount(&server)
            .await;
        let endpoints = endpoints(&[(
            forge_platform_kick::endpoint_surfaces::KICK_OAUTH,
            format!("{}/oauth", server.uri()),
        )]);
        let manager = manager(&endpoints);
        manager
            .save_from_bundle(KickAuthBundle {
                access_token: OAuthToken::new("stale-access"),
                refresh_token: OAuthToken::new("stale-refresh"),
                user_id: 7,
                username: "streamer".to_owned(),
                client_id: "client".to_owned(),
                expires_at: OffsetDateTime::UNIX_EPOCH,
            })
            .await
            .unwrap();

        let token = manager.get_valid_access_token().await.unwrap();

        assert_eq!(token, "fresh-access");
    }
}

async fn mount_channel(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v2/channels/streamer"))
        .respond_with(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                "id": CHANNEL_ID,
                "chatroom": { "id": CHATROOM_ID },
                "livestream": null
            })),
        )
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/api/v1/realtime/channels/{CHANNEL_ID}/chat/connection"
        )))
        .respond_with(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                "data": { "connections": [{
                    "provider": "pusher",
                    "credentials": { "app_key": OFFERED_APP_KEY, "cluster": "us2" }
                }] }
            })),
        )
        .mount(server)
        .await;
}

struct PathCapture<'a>(&'a mut String);

impl Callback for PathCapture<'_> {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        *self.0 = request.uri().path().to_owned();
        Ok(response)
    }
}

struct PusherPeer {
    seen: oneshot::Receiver<(String, Value)>,
    task: JoinHandle<()>,
}

impl PusherPeer {
    async fn handshake(self) -> (String, Value) {
        if let Ok(Ok(handshake)) = tokio::time::timeout(HANG_GUARD, self.seen).await {
            return handshake;
        }
        if self.task.is_finished() {
            self.task.await.unwrap();
        }
        panic!("the pusher peer never saw a subscribe frame");
    }
}

async fn spawn_pusher_peer() -> (String, PusherPeer) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket_addr = listener.local_addr().unwrap();
    let (seen_tx, seen) = oneshot::channel();
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut request_path = String::new();
        let mut ws = tokio_tungstenite::accept_hdr_async(stream, PathCapture(&mut request_path))
            .await
            .unwrap();
        while let Some(Ok(frame)) = ws.next().await {
            if let Message::Text(text) = frame {
                let frame: Value = serde_json::from_str(text.as_str()).unwrap();
                seen_tx.send((request_path, frame)).unwrap();
                break;
            }
        }
        while let Some(Ok(_)) = ws.next().await {}
    });
    (format!("ws://{socket_addr}/app"), PusherPeer { seen, task })
}

fn expected_handshake() -> (String, Value) {
    (
        format!("/app/{OFFERED_APP_KEY}"),
        json!({ "event": "pusher:subscribe", "data": { "channel": "chatrooms.4242.v2" } }),
    )
}

mod chat_socket {
    use super::*;

    #[tokio::test]
    async fn overrides_route_offered_key_handshake() {
        let channel_api = MockServer::start().await;
        mount_channel(&channel_api).await;
        let (socket_base, peer) = spawn_pusher_peer().await;
        let endpoints = endpoints(&[
            (
                forge_platform_kick::endpoint_surfaces::KICK_CHANNEL_API,
                format!("{}/api/v2", channel_api.uri()),
            ),
            (
                forge_platform_kick::endpoint_surfaces::KICK_REALTIME_API,
                format!("{}/api/v1", channel_api.uri()),
            ),
            (
                forge_platform_kick::endpoint_surfaces::KICK_CHAT_SOCKET,
                socket_base,
            ),
        ]);
        let (event_tx, _event_rx) = mpsc::channel(8);

        let handle = KickChat::new(
            &endpoints,
            "streamer".to_owned(),
            STREAMER_USER_ID,
            channel_info(&endpoints),
            realtime(&endpoints),
            PusherTiming::default(),
        )
        .connect(event_tx)
        .await
        .unwrap();
        let handshake = peer.handshake().await;
        handle.shutdown();

        assert_eq!(handshake, expected_handshake());
    }
}

mod platform {
    use super::*;

    #[tokio::test]
    async fn carries_overrides_into_chat_session_with_sender() {
        let server = MockServer::start().await;
        mount_channel(&server).await;
        Mock::given(method("POST"))
            .and(path("/public/v1/chat"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(json!({ "data": { "is_sent": true } })),
            )
            .expect(1)
            .mount(&server)
            .await;
        let (socket_base, peer) = spawn_pusher_peer().await;
        let endpoints = endpoints(&[
            (
                forge_platform_kick::endpoint_surfaces::KICK_PUBLIC_API,
                format!("{}/public/v1", server.uri()),
            ),
            (
                forge_platform_kick::endpoint_surfaces::KICK_CHANNEL_API,
                format!("{}/api/v2", server.uri()),
            ),
            (
                forge_platform_kick::endpoint_surfaces::KICK_REALTIME_API,
                format!("{}/api/v1", server.uri()),
            ),
            (
                forge_platform_kick::endpoint_surfaces::KICK_CHAT_SOCKET,
                socket_base,
            ),
        ]);
        let manager = manager(&endpoints);
        manager
            .save_from_bundle(KickAuthBundle {
                access_token: OAuthToken::new("live-access"),
                refresh_token: OAuthToken::new("live-refresh"),
                user_id: 7,
                username: "streamer".to_owned(),
                client_id: "client".to_owned(),
                expires_at: OffsetDateTime::from_unix_timestamp(FAR_FUTURE_UNIX).unwrap(),
            })
            .await
            .unwrap();
        let platform = KickPlatform::new(
            &endpoints,
            Arc::new(manager),
            Arc::new(KickSendChat::new(api(&endpoints))),
            channel_info(&endpoints),
            realtime(&endpoints),
            ban_ledger(),
            PusherTiming::default(),
        );

        platform.connect().await.unwrap();
        platform.send_message("streamer", "hello").await.unwrap();
        let handshake = peer.handshake().await;
        platform.disconnect().await.unwrap();

        assert_eq!(handshake, expected_handshake());
    }
}
