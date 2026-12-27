#![expect(clippy::unwrap_used, reason = "test fixtures")]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use forge_server::test_support::ServerDeps;
use forge_server::{OVERLAY_ROUTE, ServerConfig, ServerHandle, overlay_file_url, start_server};
use forge_storage::{
    MockGlobalsRepo, MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId,
};
use forge_types::OverlayCredential;
use futures_util::{SinkExt, StreamExt};
use reqwest::StatusCode;
use rstest::rstest;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio_tungstenite::tungstenite::Message;

const HANG_GUARD: Duration = Duration::from_secs(30);
const PAGE_NAME: &str = "page.html";
const PAGE_BODY: &str = "<p>live</p>";
const REQUEST_ID: &str = "probe-1";

const OVERLAY_IDENTITY: &str = "goal-box";
const OVERLAY_PAGE_CREDENTIAL: &str = "2f8b1d0c9a7e6f5b4c3d2e1f0a9b8c7d";

struct Running {
    handle: ServerHandle,
    addr: SocketAddr,
    _overlay_root: tempfile::TempDir,
}

fn overlay_root_with_page() -> tempfile::TempDir {
    let overlay_root = tempfile::tempdir().unwrap();
    std::fs::write(overlay_root.path().join(PAGE_NAME), PAGE_BODY).unwrap();
    overlay_root
}

async fn running() -> Running {
    let overlay_root = overlay_root_with_page();
    let mut globals = MockGlobalsRepo::new();
    globals.expect_list().returning(|| Ok(Vec::new()));
    let config = ServerDeps::new(overlay_root.path())
        .with_globals(Arc::new(globals))
        .build();
    running_on(config, overlay_root).await
}

async fn running_with_one_overlay() -> Running {
    let overlay_root = overlay_root_with_page();
    let mut overlays = MockOverlayRepo::new();
    overlays.expect_get_by_credential().returning(|credential| {
        Ok((credential.expose() == OVERLAY_PAGE_CREDENTIAL).then(served_overlay))
    });
    let config = ServerDeps::new(overlay_root.path())
        .with_overlays(Arc::new(overlays))
        .build();
    running_on(config, overlay_root).await
}

async fn running_on(config: ServerConfig, overlay_root: tempfile::TempDir) -> Running {
    let handle = start_server(config).await.unwrap();
    let addr = handle.bind_addr().await;
    Running {
        handle,
        addr,
        _overlay_root: overlay_root,
    }
}

fn served_overlay() -> OverlayDefinition {
    OverlayDefinition {
        id: OverlayId::new(OVERLAY_IDENTITY),
        display_name: "Sub goal".to_owned(),
        kind_id: "overlay.goal".to_owned(),
        enabled: true,
        position: 0,
        config: OverlayConfig::new(),
        config_schema_version: 1,
        generator_version: 0,
        source_overrides: Vec::new(),
        credential: OverlayCredential::new(OVERLAY_PAGE_CREDENTIAL),
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

impl Running {
    async fn overlay_url(&self, file_name: &str) -> String {
        let token = self.handle.overlay_token();
        overlay_file_url(&format!("http://{}", self.addr), token.expose(), file_name)
    }

    async fn api_get_status(&self, path: &str, bearer: Option<&str>) -> StatusCode {
        let request = reqwest::Client::new().get(format!("http://{}{path}", self.addr));
        let request = match bearer {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        request.send().await.unwrap().status()
    }

    async fn ws_socket(&self) -> Socket {
        let (socket, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws/v1/", self.addr))
            .await
            .unwrap();
        socket
    }

    async fn bearer_auth_request(&self) -> Value {
        json!({
            "id": "auth-1",
            "request": "auth",
            "token": self.handle.bearer_token().await.expose(),
        })
    }

    async fn ws_answer(&self, request: Value) -> Value {
        ask(&mut self.ws_socket().await, request).await
    }
}

async fn ask(socket: &mut Socket, request: Value) -> Value {
    let id = request["id"].clone();
    socket
        .send(Message::text(request.to_string()))
        .await
        .unwrap();
    tokio::time::timeout(HANG_GUARD, async {
        loop {
            let frame = socket.next().await.unwrap().unwrap();
            if let Message::Text(text) = frame {
                let answer: Value = serde_json::from_str(text.as_str()).unwrap();
                if answer["id"] == id {
                    return answer;
                }
            }
        }
    })
    .await
    .unwrap()
}

mod overlay_page {
    use super::*;

    #[tokio::test]
    async fn served_under_overlay_token() {
        let server = running().await;

        let response = reqwest::get(server.overlay_url(PAGE_NAME).await)
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.text().await.unwrap(), PAGE_BODY);
        server.handle.stop().await.unwrap();
    }

    #[tokio::test]
    async fn refused_without_token() {
        let server = running().await;

        let response = reqwest::get(format!(
            "http://{}/{OVERLAY_ROUTE}/not-the-token/{PAGE_NAME}",
            server.addr
        ))
        .await
        .unwrap();

        assert_ne!(response.status(), StatusCode::OK);
        assert_ne!(response.text().await.unwrap(), PAGE_BODY);
        server.handle.stop().await.unwrap();
    }

    #[tokio::test]
    async fn socket_authenticates_by_credential() {
        let server = running_with_one_overlay().await;

        let answer = server
            .ws_answer(json!({
                "id": REQUEST_ID,
                "request": "auth",
                "overlayCredential": OVERLAY_PAGE_CREDENTIAL,
            }))
            .await;

        assert_eq!(answer["status"], "ok");
        server.handle.stop().await.unwrap();
    }
}

mod websocket {
    use super::*;

    #[tokio::test]
    async fn answers_authenticated_request() {
        let server = running().await;
        let mut socket = server.ws_socket().await;
        let auth = ask(&mut socket, server.bearer_auth_request().await).await;
        assert_eq!(auth["status"], "ok");

        let answer = ask(
            &mut socket,
            json!({ "id": REQUEST_ID, "request": "getInfo" }),
        )
        .await;

        assert_eq!(answer["status"], "ok");
        server.handle.stop().await.unwrap();
    }

    #[tokio::test]
    async fn refuses_anonymous_mutation() {
        let server = running().await;

        let answer = server
            .ws_answer(json!({
                "id": REQUEST_ID,
                "request": "setGlobal",
                "name": "score",
                "value": 1,
            }))
            .await;

        assert_eq!(answer["status"], "error");
        assert_eq!(answer["error"]["code"], "UNAUTHENTICATED");
        server.handle.stop().await.unwrap();
    }

    #[tokio::test]
    async fn refuses_anonymous_subscribe() {
        let server = running().await;

        let answer = server
            .ws_answer(json!({
                "id": REQUEST_ID,
                "request": "subscribe",
                "events": [{ "type": "chat.message" }],
            }))
            .await;

        assert_eq!(answer["status"], "error");
        assert_eq!(answer["error"]["code"], "UNAUTHENTICATED");
        server.handle.stop().await.unwrap();
    }
}

mod api {
    use super::*;

    #[rstest]
    #[case::anonymous_refused(false, StatusCode::UNAUTHORIZED)]
    #[case::bearer_served(true, StatusCode::OK)]
    #[tokio::test]
    async fn default_server_read(#[case] with_bearer: bool, #[case] expected: StatusCode) {
        let server = running().await;
        let bearer = server.handle.bearer_token().await;

        let status = server
            .api_get_status("/api/v1/globals", with_bearer.then(|| bearer.expose()))
            .await;

        assert_eq!(status, expected);
        server.handle.stop().await.unwrap();
    }
}
