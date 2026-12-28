use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use forge_events::{ConnectionState, EventPublisher};
use forge_net::TokenBucketRateLimiter;
use forge_platform_core::{BuiltinStatus, ChatPlatform};
use forge_storage::CredentialsRepo;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use wiremock::{Match, Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::account::broadcaster::BroadcasterIdentity;
use crate::account::identity::BroadcasterTier;
use crate::builtin::TwitchIntegrationBundle;
use crate::chat_platform::TwitchPlatform;
use crate::config::{ClientSettings, HELIX_BUDGET_CAPACITY, HELIX_BUDGET_WINDOW};
use crate::credentials_manager::TwitchCredentialsManager;
use crate::error::TwitchError;
use crate::helix::HelixMethod;
use crate::lifecycle::TwitchLifecycle;
use crate::subscriptions::SubscriptionTracker;

use super::{
    MockCreds, endpoints_with, helix_gateway_at, identity_holding, oauth_client_at,
    unreachable_oauth_client,
};

const CLIENT_ID: &str = "test-client";
const LOGIN: &str = "streamer";
const USERS_PATH: &str = "/helix/users";
const STREAMS_PATH: &str = "/helix/streams";
const EVENTSUB_PATH: &str = "/helix/eventsub/subscriptions";
const BACKGROUND_PRIORITY: u8 = 50;
const SCRIPT_PRIORITY: u8 = 100;
const UNREACHABLE_API: &str = "http://127.0.0.1:0";
const IDLE_BACKGROUND: &[&str] = &[STREAMS_PATH];
const CONNECTED_BACKGROUND: &[&str] = &[
    USERS_PATH,
    STREAMS_PATH,
    EVENTSUB_PATH,
    "/helix/goals",
    "/helix/polls",
    "/helix/predictions",
    "/helix/moderation/shield_mode",
    "/helix/chat/badges",
    "/helix/chat/badges/global",
];

pub(crate) type Reply = Result<Value, TwitchError>;

#[derive(Debug, Clone)]
pub(crate) struct SeenRequest {
    pub(crate) method: HelixMethod,
    pub(crate) path: String,
    pub(crate) query: Vec<(String, String)>,
    pub(crate) body: Option<Value>,
}

fn helix_method(request: &Request) -> HelixMethod {
    match request.method.as_str() {
        "POST" => HelixMethod::Post,
        "PATCH" => HelixMethod::Patch,
        "PUT" => HelixMethod::Put,
        "DELETE" => HelixMethod::Delete,
        _ => HelixMethod::Get,
    }
}

fn seen(request: &Request) -> SeenRequest {
    SeenRequest {
        method: helix_method(request),
        path: request.url.path().to_owned(),
        query: request
            .url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect(),
        body: serde_json::from_slice(&request.body).ok(),
    }
}

fn is_background(background: &[&str], request: &Request) -> bool {
    background.contains(&request.url.path())
}

struct ScriptedPath(&'static [&'static str]);

impl Match for ScriptedPath {
    fn matches(&self, request: &Request) -> bool {
        !is_background(self.0, request)
    }
}

struct Script(Mutex<VecDeque<Reply>>);

pub(crate) fn reply_template(reply: Reply) -> ResponseTemplate {
    match reply {
        Ok(body) => ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(body),
        Err(TwitchError::Http { status, body }) => {
            ResponseTemplate::new(status).set_body_string(body)
        }
        Err(TwitchError::RateLimited) => {
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS.as_u16())
        }
        Err(TwitchError::ReauthRequired) => {
            ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED.as_u16())
        }
        Err(other) => panic!("no HTTP answer produces {other:?}"),
    }
}

impl Respond for Script {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        let next = self.0.lock().unwrap().pop_front();
        reply_template(next.unwrap_or(Ok(Value::Null)))
    }
}

fn broadcaster_type(tier: BroadcasterTier) -> &'static str {
    match tier {
        BroadcasterTier::Partner => "partner",
        BroadcasterTier::Affiliate => "affiliate",
        BroadcasterTier::Standard => "",
    }
}

fn background_answer(path: &str, tier: BroadcasterTier) -> ResponseTemplate {
    match path {
        USERS_PATH => {
            ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(json!({
                "data": [{ "id": super::SELF_USER_ID, "broadcaster_type": broadcaster_type(tier) }]
            }))
        }
        EVENTSUB_PATH => ResponseTemplate::new(reqwest::StatusCode::ACCEPTED.as_u16())
            .set_body_json(json!({
                "data": [{ "id": "sub-1", "type": "generic", "condition": {} }]
            })),
        _ => ResponseTemplate::new(reqwest::StatusCode::OK.as_u16())
            .set_body_json(json!({ "data": [] })),
    }
}

async fn mount_background(
    server: &MockServer,
    background: &'static [&'static str],
    tier: BroadcasterTier,
) {
    for path in background {
        Mock::given(wiremock::matchers::path(*path))
            .respond_with(background_answer(path, tier))
            .with_priority(BACKGROUND_PRIORITY)
            .mount(server)
            .await;
    }
}

pub(crate) struct ScriptedHelix {
    server: MockServer,
    background: &'static [&'static str],
}

impl ScriptedHelix {
    pub(crate) fn server(&self) -> &MockServer {
        &self.server
    }

    pub(crate) async fn requests(&self) -> Vec<SeenRequest> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|request| !is_background(self.background, request))
            .map(seen)
            .collect()
    }

    pub(crate) async fn call_count(&self) -> usize {
        self.requests().await.len()
    }

    pub(crate) async fn request(&self, index: usize) -> SeenRequest {
        self.requests().await.swap_remove(index)
    }

    pub(crate) async fn last_request(&self) -> SeenRequest {
        self.requests()
            .await
            .pop()
            .expect("no scripted helix request was sent")
    }
}

async fn welcome_then_idle() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let welcome = json!({
                    "metadata": { "message_type": "session_welcome", "message_id": "welcome-1" },
                    "payload": { "session": { "id": "sess-1", "reconnect_url": null } },
                });
                if socket
                    .send(Message::Text(welcome.to_string().into()))
                    .await
                    .is_err()
                {
                    return;
                }
                while let Some(Ok(frame)) = socket.next().await {
                    if matches!(frame, Message::Close(_)) {
                        return;
                    }
                }
            });
        }
    });
    url
}

pub(crate) struct LiveSetup {
    pub(crate) connected: bool,
    pub(crate) tier: BroadcasterTier,
    pub(crate) creds: Arc<dyn CredentialsRepo>,
    pub(crate) tracker: SubscriptionTracker,
    pub(crate) broadcaster_id: String,
    pub(crate) replies: Vec<Reply>,
    pub(crate) api_reachable: bool,
    pub(crate) helix_failures: Option<Arc<dyn EventPublisher>>,
    pub(crate) oauth_base: Option<String>,
}

impl Default for LiveSetup {
    fn default() -> Self {
        Self {
            connected: false,
            tier: BroadcasterTier::Standard,
            creds: Arc::new(MockCreds::with_identity()),
            tracker: SubscriptionTracker::default(),
            broadcaster_id: "1".to_owned(),
            replies: Vec::new(),
            api_reachable: true,
            helix_failures: None,
            oauth_base: None,
        }
    }
}

impl LiveSetup {
    pub(crate) fn connected_as(tier: BroadcasterTier, broadcaster_id: &str) -> Self {
        Self {
            connected: true,
            tier,
            broadcaster_id: broadcaster_id.to_owned(),
            ..Self::default()
        }
    }

    pub(crate) fn answering(self, replies: Vec<Reply>) -> Self {
        Self { replies, ..self }
    }
}

pub(crate) async fn live_bundle(setup: LiveSetup) -> (ScriptedHelix, Arc<TwitchIntegrationBundle>) {
    let LiveSetup {
        connected,
        tier,
        creds,
        tracker,
        broadcaster_id,
        replies,
        api_reachable,
        helix_failures,
        oauth_base,
    } = setup;
    let background = if connected {
        CONNECTED_BACKGROUND
    } else {
        IDLE_BACKGROUND
    };
    let server = MockServer::start().await;
    Mock::given(ScriptedPath(background))
        .respond_with(Script(Mutex::new(replies.into())))
        .with_priority(SCRIPT_PRIORITY)
        .mount(&server)
        .await;
    mount_background(&server, background, tier).await;
    let socket = if connected {
        welcome_then_idle().await
    } else {
        "ws://127.0.0.1:0".to_owned()
    };
    let api = if api_reachable {
        server.uri()
    } else {
        UNREACHABLE_API.to_owned()
    };
    let endpoints = endpoints_with(&[
        (crate::endpoint_surfaces::TWITCH_API, api.as_str()),
        (
            crate::endpoint_surfaces::TWITCH_EVENTSUB_SOCKET,
            socket.as_str(),
        ),
    ]);
    let oauth = match oauth_base {
        Some(base) => oauth_client_at(&base, CLIENT_ID),
        None => unreachable_oauth_client(CLIENT_ID),
    };
    let manager = Arc::new(TwitchCredentialsManager::new(oauth, Arc::clone(&creds)));
    let broadcaster = BroadcasterIdentity::new(broadcaster_id, LOGIN).unwrap();
    let platform = Arc::new(TwitchPlatform::new(
        ClientSettings {
            client_id: CLIENT_ID.to_owned(),
            endpoints: endpoints.clone(),
        },
        identity_holding(Some(broadcaster)).1,
        creds,
        manager,
        tracker,
        match helix_failures {
            Some(bus) => crate::helix_gateway::helix_gateway(
                &endpoints,
                Arc::new(TokenBucketRateLimiter::new(
                    HELIX_BUDGET_CAPACITY,
                    HELIX_BUDGET_WINDOW,
                )),
                bus,
            )
            .unwrap(),
            None => helix_gateway_at(&api),
        },
        TwitchLifecycle::new(),
    ));
    let bundle = TwitchIntegrationBundle::new(Some(LOGIN.to_owned()), Arc::clone(&platform))
        .expect("broadcaster identity yields a bundle");
    if connected {
        platform.connect().await.expect("chat session starts");
        forge_test_support::settle_until("chat session reports connected", || {
            bundle.connection() == ConnectionState::Connected
        })
        .await;
        forge_test_support::settle_until("broadcaster tier resolved", || bundle.tier() == tier)
            .await;
    }
    (ScriptedHelix { server, background }, bundle)
}

pub(crate) struct LiveBundle {
    pub(crate) scripted: ScriptedHelix,
    bundle: Arc<TwitchIntegrationBundle>,
}

impl LiveBundle {
    pub(crate) async fn start(setup: LiveSetup) -> Self {
        let (scripted, bundle) = live_bundle(setup).await;
        Self { scripted, bundle }
    }
}

impl std::ops::Deref for LiveBundle {
    type Target = Arc<TwitchIntegrationBundle>;

    fn deref(&self) -> &Self::Target {
        &self.bundle
    }
}
