use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use forge_emulator::EmulatorError;
use forge_emulator::harness::overlay::{OverlayPage, PageEndpoint};
use rstest::rstest;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio::time::Instant;

const DEADLINE: Duration = Duration::from_secs(30);
const IDENTITY: &str = "alert-box";
const OVERLAY_TOKEN: &str = "fgo_stub-overlay-token";
const CREDENTIAL: &str = "0123456789abcdef0123456789abcdef";
const CONTENT: &str =
    r#"{"frame":"content","content":{"headline":"alice raised an alert"},"durationMs":5000}"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Behaviour {
    Accept,
    AnswerThenDeliver,
    DeliverThenAnswer,
    Refuse,
}

#[derive(Default)]
struct Seen {
    config_origin: Option<String>,
    socket_origin: Option<String>,
    credential: Option<String>,
}

#[derive(Clone)]
struct StubState {
    seen: Arc<Mutex<Seen>>,
    behaviour: Behaviour,
    document: Arc<Option<String>>,
}

struct Stub {
    endpoint: PageEndpoint,
    seen: Arc<Mutex<Seen>>,
    task: JoinHandle<()>,
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Stub {
    async fn start(behaviour: Behaviour, document: Option<String>) -> Self {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let state = StubState {
            seen: Arc::clone(&seen),
            behaviour,
            document: Arc::new(document),
        };
        let router = Router::new()
            .route(
                &format!("/overlays/{OVERLAY_TOKEN}/{IDENTITY}/config.json"),
                get(serve_config),
            )
            .route("/ws/v1/", get(upgrade))
            .with_state(state);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Self {
            endpoint: PageEndpoint::loopback(addr.port(), OVERLAY_TOKEN).unwrap(),
            seen,
            task,
        }
    }

    async fn open(&self) -> Result<OverlayPage, EmulatorError> {
        OverlayPage::open(&self.endpoint, IDENTITY, DEADLINE).await
    }

    fn seen(&self) -> (Option<String>, Option<String>, Option<String>) {
        let seen = self.seen.lock().unwrap();
        (
            seen.config_origin.clone(),
            seen.socket_origin.clone(),
            seen.credential.clone(),
        )
    }
}

fn default_document() -> String {
    json!({
        "documentVersion": 1,
        "overlayId": IDENTITY,
        "credential": CREDENTIAL,
        "config": { "headline": "stored headline" },
    })
    .to_string()
}

async fn serve_config(State(state): State<StubState>, headers: HeaderMap) -> Response {
    state.seen.lock().unwrap().config_origin = origin_of(&headers);
    match state.document.as_ref() {
        Some(body) => Response::builder()
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.clone().into())
            .unwrap(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(axum::body::Body::empty())
            .unwrap(),
    }
}

async fn upgrade(
    upgrade: WebSocketUpgrade,
    State(state): State<StubState>,
    headers: HeaderMap,
) -> Response {
    state.seen.lock().unwrap().socket_origin = origin_of(&headers);
    upgrade.on_upgrade(move |socket| converse(socket, state))
}

fn origin_of(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

async fn converse(mut socket: WebSocket, state: StubState) {
    let Some(Ok(Message::Text(text))) = socket.recv().await else {
        return;
    };
    let request: Value = serde_json::from_str(&text).unwrap();
    state.seen.lock().unwrap().credential = request
        .get("overlayCredential")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let answer = match state.behaviour {
        Behaviour::Refuse => json!({
            "id": "1",
            "status": "error",
            "error": { "code": "AUTH_FAILED", "message": "invalid credential" },
        }),
        _ => json!({ "id": "1", "status": "ok", "authenticated": true }),
    }
    .to_string();

    if state.behaviour == Behaviour::DeliverThenAnswer {
        let _ = socket.send(Message::Text(CONTENT.into())).await;
    }
    let _ = socket.send(Message::Text(answer.into())).await;
    if state.behaviour == Behaviour::AnswerThenDeliver {
        let _ = socket.send(Message::Text(CONTENT.into())).await;
    }
    if state.behaviour == Behaviour::Refuse {
        let _ = socket.send(Message::Close(None)).await;
        return;
    }
    while socket.recv().await.is_some() {}
}

async fn first_frame(page: &OverlayPage) -> Value {
    page.wait_until(Instant::now() + DEADLINE, |frames| !frames.is_empty())
        .await;
    page.read(|frames| {
        frames
            .first()
            .map(|frame| frame.raw.clone())
            .expect("a frame arrived before the deadline")
    })
}

mod open {
    use super::*;

    #[tokio::test]
    async fn presents_config_credential() {
        let stub = Stub::start(Behaviour::Accept, Some(default_document())).await;

        let page = stub.open().await.expect("forge accepted the page");

        let (_, _, credential) = stub.seen();
        assert_eq!(page.identity(), IDENTITY);
        assert_eq!(credential.as_deref(), Some(CREDENTIAL));
    }

    #[tokio::test]
    async fn sends_endpoint_origin() {
        let stub = Stub::start(Behaviour::Accept, Some(default_document())).await;

        stub.open().await.expect("forge accepted the page");

        let (config_origin, socket_origin, _) = stub.seen();
        let origin = stub.endpoint.origin();
        assert_eq!(
            (config_origin.as_deref(), socket_origin.as_deref()),
            (Some(origin.as_str()), Some(origin.as_str())),
            "a page forge would serve is always same-origin; a client that omits Origin never exercises the check"
        );
    }

    #[rstest]
    #[case::unwritten_overlay_files(Behaviour::Accept, None, "answered 404")]
    #[case::config_without_credential(
        Behaviour::Accept,
        Some(json!({ "overlayId": IDENTITY, "config": {} }).to_string()),
        "carries no page credential"
    )]
    #[case::config_with_empty_credential(
        Behaviour::Accept,
        Some(json!({ "credential": "", "config": {} }).to_string()),
        "carries no page credential"
    )]
    #[case::credential_no_longer_honoured(
        Behaviour::Refuse,
        Some(default_document()),
        "invalid credential"
    )]
    #[tokio::test]
    async fn names_failed_half_when_refused(
        #[case] behaviour: Behaviour,
        #[case] document: Option<String>,
        #[case] expected: &str,
    ) {
        let stub = Stub::start(behaviour, document).await;

        let refusal = stub.open().await;

        let rendered = match &refusal {
            Err(e) => e.to_string(),
            Ok(_) => panic!("the page opened anyway"),
        };
        assert!(
            rendered.contains(expected),
            "`{rendered}` does not say `{expected}`"
        );
        assert!(
            rendered.contains(IDENTITY),
            "`{rendered}` does not name the overlay"
        );
    }
}

mod frames {
    use super::*;

    #[tokio::test]
    async fn records_raw_frame() {
        let stub = Stub::start(Behaviour::AnswerThenDeliver, Some(default_document())).await;
        let page = stub.open().await.expect("forge accepted the page");

        let frame = first_frame(&page).await;

        assert_eq!(
            frame,
            serde_json::from_str::<Value>(CONTENT).unwrap(),
            "a report is only evidence while the frame reaches it unaltered"
        );
    }

    #[tokio::test]
    async fn take_returns_frames_once() {
        let stub = Stub::start(Behaviour::AnswerThenDeliver, Some(default_document())).await;
        let page = stub.open().await.expect("forge accepted the page");
        first_frame(&page).await;

        assert_eq!(page.take_frames().len(), 1);
        assert!(page.take_frames().is_empty());
    }

    #[tokio::test]
    async fn take_empties_page() {
        let stub = Stub::start(Behaviour::AnswerThenDeliver, Some(default_document())).await;
        let page = stub.open().await.expect("forge accepted the page");
        first_frame(&page).await;

        page.take_frames();

        assert!(page.is_empty());
    }

    #[tokio::test]
    async fn records_content_delivered_before_credential_answer() {
        let stub = Stub::start(Behaviour::DeliverThenAnswer, Some(default_document())).await;
        let page = stub.open().await.expect("forge accepted the page");

        let frame = first_frame(&page).await;

        assert_eq!(
            frame["content"]["headline"],
            json!("alice raised an alert"),
            "forge replays retained content from inside the credential check, so a page that only starts listening afterwards would miss a replay"
        );
    }
}
