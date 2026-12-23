use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;

use crate::lifecycle::server::AppState;
use crate::protocol::{
    WsErrorCode, WsResponse, handle_do_action, handle_get_actions, handle_get_active_viewers,
    handle_get_events, handle_get_global, handle_get_globals, handle_get_info,
    handle_get_overlay_files, handle_get_user_globals, handle_replay_event, handle_set_global,
    handle_trigger_code_event, merge_payload,
};

const ACTION_VERB_SUFFIX: &str = ":do";
const REPLAY_VERB_SUFFIX: &str = ":replay";

fn not_found() -> Response {
    ws_response_to_http(WsResponse::error(WsErrorCode::NotFound, "no such route"))
}

fn ws_response_to_http(resp: WsResponse) -> Response {
    match resp {
        WsResponse::Ok(data) => {
            let mut body = serde_json::Map::new();
            body.insert("status".into(), "ok".into());
            merge_payload(&mut body, &data);
            (StatusCode::OK, Json(serde_json::Value::Object(body))).into_response()
        }
        WsResponse::Error { code, message } => {
            let status = match code {
                WsErrorCode::Unauthenticated | WsErrorCode::AuthFailed => StatusCode::UNAUTHORIZED,
                WsErrorCode::NotFound => StatusCode::NOT_FOUND,
                WsErrorCode::InvalidPayload => StatusCode::BAD_REQUEST,
                WsErrorCode::RuntimeError | WsErrorCode::TooManySubscriptions => {
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            };
            let body = serde_json::json!({
                "status": "error",
                "error": {
                    "code": code.as_str(),
                    "message": message,
                }
            });
            (status, Json(body)).into_response()
        }
    }
}

async fn get_info(State(state): State<AppState>) -> Response {
    let services = state.services();
    ws_response_to_http(handle_get_info(&services).await)
}

async fn get_actions(State(state): State<AppState>) -> Response {
    let services = state.services();
    ws_response_to_http(handle_get_actions(&services).await)
}

#[derive(Deserialize)]
struct DoActionBody {
    #[serde(default)]
    args: serde_json::Value,
}

async fn do_action_wildcard(
    State(state): State<AppState>,
    Path(id_do): Path<String>,
    body: Option<Json<DoActionBody>>,
) -> Response {
    let Some(id) = id_do.strip_suffix(ACTION_VERB_SUFFIX).map(str::to_owned) else {
        return not_found();
    };
    let services = state.services();
    let args = body.map(|b| b.0.args).unwrap_or(serde_json::Value::Null);
    ws_response_to_http(handle_do_action(id, args, &services).await)
}

async fn get_globals(State(state): State<AppState>) -> Response {
    let services = state.services();
    ws_response_to_http(handle_get_globals(&services).await)
}

async fn get_global(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let services = state.services();
    ws_response_to_http(handle_get_global(name, &services).await)
}

#[derive(Deserialize)]
struct SetGlobalBody {
    value: serde_json::Value,
    #[serde(default)]
    persisted: bool,
}

async fn set_global(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<SetGlobalBody>,
) -> Response {
    let services = state.services();
    ws_response_to_http(handle_set_global(name, body.value, body.persisted, &services).await)
}

#[derive(Deserialize)]
struct UserGlobalsQuery {
    #[serde(rename = "broadcasterId")]
    broadcaster_id: String,
    #[serde(rename = "userId")]
    user_id: Option<String>,
}

async fn get_user_globals(
    State(state): State<AppState>,
    Query(q): Query<UserGlobalsQuery>,
) -> Response {
    let services = state.services();
    ws_response_to_http(handle_get_user_globals(q.broadcaster_id, q.user_id, &services).await)
}

#[derive(Deserialize)]
struct TriggerCodeEventBody {
    #[serde(default)]
    args: serde_json::Value,
}

async fn trigger_code_event(
    State(state): State<AppState>,
    Path(name): Path<String>,
    body: Option<Json<TriggerCodeEventBody>>,
) -> Response {
    let services = state.services();
    let args = body.map(|b| b.0.args).unwrap_or(serde_json::Value::Null);
    ws_response_to_http(handle_trigger_code_event(name, args, &services).await)
}

#[derive(Deserialize)]
struct GetEventsQuery {
    limit: Option<u32>,
    since: Option<String>,
}

async fn get_events(State(state): State<AppState>, Query(q): Query<GetEventsQuery>) -> Response {
    let services = state.services();
    ws_response_to_http(handle_get_events(q.limit, q.since, &services).await)
}

async fn replay_event_wildcard(
    State(state): State<AppState>,
    Path(id_replay): Path<String>,
) -> Response {
    let Some(id) = id_replay
        .strip_suffix(REPLAY_VERB_SUFFIX)
        .map(str::to_owned)
    else {
        return not_found();
    };
    let services = state.services();
    ws_response_to_http(handle_replay_event(id, &services).await)
}

async fn get_viewers(State(state): State<AppState>) -> Response {
    let services = state.services();
    ws_response_to_http(handle_get_active_viewers(&services).await)
}

#[derive(Deserialize)]
struct OverlayFilesQuery {
    recursive: Option<bool>,
}

async fn get_overlay_files(
    State(state): State<AppState>,
    Query(q): Query<OverlayFilesQuery>,
) -> Response {
    let services = state.services();
    ws_response_to_http(handle_get_overlay_files(q.recursive.unwrap_or(false), &services).await)
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/info", get(get_info))
        .route("/actions", get(get_actions))
        .route("/actions/{*id_do}", post(do_action_wildcard))
        .route("/globals", get(get_globals))
        .route("/globals/{name}", get(get_global).post(set_global))
        .route("/user-globals", get(get_user_globals))
        .route("/code-events/{name}", post(trigger_code_event))
        .route("/events", get(get_events))
        .route("/events/{*id_replay}", post(replay_event_wildcard))
        .route("/viewers", get(get_viewers))
        .route("/overlay-files", get(get_overlay_files))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::net::TcpListener;

    use crate::ServerHandle;
    use crate::access::auth::AuthState;
    use crate::test_support::fixtures::{TestDataProvider, app_state_over, bearer_creds};

    async fn make_test_server(
        auth_required_for_reads: bool,
        token: &str,
    ) -> (ServerHandle, std::net::SocketAddr) {
        let creds = bearer_creds(token);
        let auth = AuthState::load(auth_required_for_reads, &*creds)
            .await
            .expect("auth load");
        let mut tdp = TestDataProvider::new();
        tdp.globals().expect_list().returning(|| Ok(vec![]));
        tdp.globals().expect_get().returning(|_| Ok(None));
        tdp.globals().expect_set().returning(|_, _, _| Ok(()));
        let state = app_state_over(auth, creds, Arc::new(tdp));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let bind_addr = addr;
        let (run_state_tx, _run_state_rx) = tokio::sync::watch::channel(true);
        let (join, shutdown_tx) = crate::lifecycle::server::serve_on_with_shutdown(
            listener,
            state.clone(),
            run_state_tx.clone(),
        );
        (
            crate::ServerHandle::new(join, shutdown_tx, state, bind_addr, run_state_tx),
            addr,
        )
    }

    #[tokio::test]
    async fn a_post_without_the_verb_suffix_is_404_instead_of_running_the_target() {
        let (handle, addr) = make_test_server(false, "fg_tok").await;

        for path in ["actions/some-action", "events/some-event"] {
            let resp = reqwest::Client::new()
                .post(format!("http://{addr}/api/v1/{path}"))
                .header("Authorization", "Bearer fg_tok")
                .send()
                .await
                .expect("request");
            assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND, "{path}");
            let body: serde_json::Value = resp.json().await.expect("json");
            assert_eq!(body["error"]["code"], "NOT_FOUND", "{path}");
            assert_eq!(body["status"], "error", "{path}");
        }

        handle.stop().await.expect("stop");
    }

    #[tokio::test]
    async fn an_http_body_keeps_its_status_when_the_payload_has_a_status_key() {
        let response = super::ws_response_to_http(crate::protocol::WsResponse::Ok(
            serde_json::json!({ "status": "error", "value": 1 }),
        ));

        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let body: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(body, serde_json::json!({ "status": "ok", "value": 1 }));
    }

    #[tokio::test]
    async fn rest_event_history_reports_the_event_severity() {
        let creds = bearer_creds("fg_tok");
        let auth = AuthState::load(false, &*creds).await.expect("auth load");
        let state = app_state_over(auth, creds, Arc::new(TestDataProvider::new()));
        let mut warned = forge_events::Event::new(
            forge_events::EventSource::Twitch,
            "chat.send.fallback",
            serde_json::json!({}),
        );
        warned.severity = forge_events::EventSeverity::Warning;
        state.bus.publish(warned);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let (run_state_tx, _run_state_rx) = tokio::sync::watch::channel(true);
        let (join, shutdown_tx) = crate::lifecycle::server::serve_on_with_shutdown(
            listener,
            state.clone(),
            run_state_tx.clone(),
        );
        let handle = ServerHandle::new(join, shutdown_tx, state, addr, run_state_tx);

        let body: serde_json::Value = reqwest::Client::new()
            .get(format!("http://{addr}/api/v1/events"))
            .header("Authorization", "Bearer fg_tok")
            .send()
            .await
            .expect("request")
            .json()
            .await
            .expect("json");

        assert_eq!(body["events"][0]["severity"], "warning", "{body}");
        handle.stop().await.expect("stop");
    }

    #[tokio::test]
    async fn get_info_with_bearer_returns_200_with_version() {
        let (handle, addr) = make_test_server(false, "fg_tok").await;
        let resp = reqwest::Client::new()
            .get(format!("http://{addr}/api/v1/info"))
            .header("Authorization", "Bearer fg_tok")
            .send()
            .await
            .expect("request");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let body: serde_json::Value = resp.json().await.expect("json");
        assert!(body.get("version").is_some(), "missing version field");
        handle.stop().await.expect("stop");
    }

    #[tokio::test]
    async fn get_info_without_bearer_returns_401_when_reads_required() {
        let (handle, addr) = make_test_server(true, "fg_tok").await;
        let resp = reqwest::get(format!("http://{addr}/api/v1/info"))
            .await
            .expect("request");
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
        handle.stop().await.expect("stop");
    }

    #[tokio::test]
    async fn get_info_without_bearer_returns_200_when_reads_not_required() {
        let (handle, addr) = make_test_server(false, "fg_tok").await;
        let resp = reqwest::get(format!("http://{addr}/api/v1/info"))
            .await
            .expect("request");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let body: serde_json::Value = resp.json().await.expect("json");
        assert!(body.get("version").is_some(), "missing version field");
        handle.stop().await.expect("stop");
    }

    #[tokio::test]
    async fn get_globals_with_bearer_returns_200() {
        let (handle, addr) = make_test_server(false, "fg_tok").await;
        let resp = reqwest::Client::new()
            .get(format!("http://{addr}/api/v1/globals"))
            .header("Authorization", "Bearer fg_tok")
            .send()
            .await
            .expect("request");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let body: serde_json::Value = resp.json().await.expect("json");
        assert!(body.get("globals").is_some(), "missing globals field");
        handle.stop().await.expect("stop");
    }

    #[tokio::test]
    async fn post_set_global_with_bearer_returns_200() {
        let (handle, addr) = make_test_server(false, "fg_tok").await;
        let resp = reqwest::Client::new()
            .post(format!("http://{addr}/api/v1/globals/foo"))
            .header("Authorization", "Bearer fg_tok")
            .json(&serde_json::json!({ "value": 42 }))
            .send()
            .await
            .expect("request");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        handle.stop().await.expect("stop");
    }

    #[tokio::test]
    async fn post_set_global_without_bearer_returns_401() {
        let (handle, addr) = make_test_server(false, "fg_tok").await;
        let resp = reqwest::Client::new()
            .post(format!("http://{addr}/api/v1/globals/foo"))
            .json(&serde_json::json!({ "value": 42 }))
            .send()
            .await
            .expect("request");
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
        handle.stop().await.expect("stop");
    }
}
