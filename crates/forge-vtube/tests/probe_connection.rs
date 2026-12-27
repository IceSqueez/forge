#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]
use std::time::Duration;

use forge_vtube::{VTubeConfig, VTubeError, VTubeTiming, probe_connection};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;

const SHORT_BUDGET: Duration = Duration::from_millis(50);
const HANG_GUARD: Duration = forge_test_support::HANG_GUARD;
const BEYOND_ANY_GUARD: Duration = Duration::from_secs(100 * 24 * 3600);

async fn bind_loopback() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

async fn serve_one_reply(
    listener: TcpListener,
    reply: String,
    seen: Option<oneshot::Sender<String>>,
) {
    let Ok((stream, _)) = listener.accept().await else {
        return;
    };
    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    let Ok(Some(Ok(Message::Text(text)))) = tokio::time::timeout(HANG_GUARD, socket.next()).await
    else {
        return;
    };
    if let Some(tx) = seen {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = tx.send(text.to_string());
    }
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the receiver may already be gone"
    )]
    let _ = socket.send(Message::Text(reply.into())).await;
    while let Some(Ok(_)) = socket.next().await {}
}

async fn serve_silence(listener: TcpListener) {
    let Ok((stream, _)) = listener.accept().await else {
        return;
    };
    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    while let Some(Ok(_)) = socket.next().await {}
}

async fn probe_against(
    reply: serde_json::Value,
) -> Result<forge_vtube::VTubeProbeResult, VTubeError> {
    let (listener, port) = bind_loopback().await;
    let server = tokio::spawn(serve_one_reply(listener, reply.to_string(), None));
    let outcome = probe_connection(&VTubeConfig {
        endpoint: format!("ws://127.0.0.1:{port}/"),
        ..VTubeConfig::default()
    })
    .await;
    server.abort();
    outcome
}

fn expect_error(outcome: Result<forge_vtube::VTubeProbeResult, VTubeError>) -> VTubeError {
    match outcome {
        Err(e) => e,
        Ok(_) => panic!("the probe reported success against a peer that never served VTS state"),
    }
}

async fn probe_with_timing(timing: VTubeTiming) -> VTubeError {
    let (listener, port) = bind_loopback().await;
    let error = expect_error(
        probe_connection(&VTubeConfig {
            endpoint: format!("ws://127.0.0.1:{port}/"),
            timing,
            ..VTubeConfig::default()
        })
        .await,
    );
    drop(listener);
    error
}

fn api_state_response(data: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "apiName": "VTubeStudioPublicAPI",
        "apiVersion": "1.0",
        "requestID": "probe",
        "messageType": "APIStateResponse",
        "data": data,
    })
}

#[tokio::test]
async fn reads_version_session_flag_from_api_state_response() {
    let result = probe_against(api_state_response(serde_json::json!({
        "active": true,
        "vTubeStudioVersion": "1.30.1",
        "currentSessionAuthenticated": true,
    })))
    .await
    .unwrap();

    assert_eq!(
        (
            result.vtube_studio_version.as_str(),
            result.already_authenticated
        ),
        ("1.30.1", true)
    );
}

#[tokio::test]
async fn sends_api_state_request() {
    let (listener, port) = bind_loopback().await;
    let (seen_tx, seen_rx) = oneshot::channel();
    let server = tokio::spawn(serve_one_reply(
        listener,
        api_state_response(serde_json::json!({})).to_string(),
        Some(seen_tx),
    ));

    #[expect(
        clippy::let_underscore_must_use,
        reason = "only completion matters here"
    )]
    let _ = probe_connection(&VTubeConfig {
        endpoint: format!("ws://127.0.0.1:{port}/"),
        ..VTubeConfig::default()
    })
    .await;

    let sent: serde_json::Value = serde_json::from_str(&seen_rx.await.unwrap()).unwrap();
    server.abort();
    assert_eq!(sent["messageType"], "APIStateRequest");
}

#[tokio::test]
async fn defaults_missing_version_fields() {
    let result = probe_against(api_state_response(serde_json::json!({})))
        .await
        .unwrap();

    assert_eq!(
        (
            result.vtube_studio_version.as_str(),
            result.already_authenticated
        ),
        ("unknown", false)
    );
}

#[tokio::test]
async fn rejects_other_message_type_naming_it() {
    let error = expect_error(
        probe_against(serde_json::json!({
            "messageType": "APIError",
            "data": { "errorID": 1, "message": "unknown request" },
        }))
        .await,
    );

    let VTubeError::Request { message } = &error else {
        panic!("expected a request failure, got {error:?}");
    };
    assert!(
        message.contains("APIError"),
        "the received message type was dropped from: {message}"
    );
}

#[tokio::test]
async fn returns_json_error_for_non_json_reply() {
    let (listener, port) = bind_loopback().await;
    let server = tokio::spawn(serve_one_reply(
        listener,
        "not json at all".to_owned(),
        None,
    ));

    let error = expect_error(
        probe_connection(&VTubeConfig {
            endpoint: format!("ws://127.0.0.1:{port}/"),
            ..VTubeConfig::default()
        })
        .await,
    );

    server.abort();
    assert!(
        matches!(error, VTubeError::Json(_)),
        "expected a deserialization failure, got {error:?}"
    );
}

#[tokio::test]
async fn returns_connect_error_when_port_drops_connections() {
    let (listener, port) = bind_loopback().await;
    let server = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            drop(stream);
        }
    });

    let error = expect_error(
        probe_connection(&VTubeConfig {
            endpoint: format!("ws://127.0.0.1:{port}/"),
            ..VTubeConfig::default()
        })
        .await,
    );
    server.abort();

    assert!(
        matches!(error, VTubeError::Connect { .. }),
        "expected a connect failure, got {error:?}"
    );
}

#[tokio::test]
async fn times_out_at_probe_budget_when_peer_never_answers() {
    let (listener, port) = bind_loopback().await;
    let server = tokio::spawn(serve_silence(listener));

    let error = expect_error(
        probe_connection(&VTubeConfig {
            endpoint: format!("ws://127.0.0.1:{port}/"),
            timing: VTubeTiming {
                probe_timeout: SHORT_BUDGET,
                ..VTubeTiming::default()
            },
            ..VTubeConfig::default()
        })
        .await,
    );

    server.abort();
    assert!(
        matches!(error, VTubeError::Timeout),
        "expected the probe deadline to fire, got {error:?}"
    );
}

#[tokio::test]
async fn stalled_upgrade_returns_connect_timeout_when_connect_budget_shorter() {
    let error = probe_with_timing(VTubeTiming {
        connect_timeout: SHORT_BUDGET,
        probe_timeout: HANG_GUARD,
        ..VTubeTiming::default()
    })
    .await;

    assert!(
        matches!(&error, VTubeError::Connect { detail, .. } if *detail == VTubeError::Timeout.to_string()),
        "{error:?}"
    );
}

#[tokio::test]
async fn stalled_upgrade_returns_timeout_when_probe_budget_shorter() {
    let error = probe_with_timing(VTubeTiming {
        connect_timeout: BEYOND_ANY_GUARD,
        probe_timeout: SHORT_BUDGET,
        ..VTubeTiming::default()
    })
    .await;

    assert!(matches!(error, VTubeError::Timeout), "{error:?}");
}

#[tokio::test]
async fn reports_dial_failure_code_when_nothing_listens() {
    let (refusing, port) = bind_loopback().await;
    drop(refusing);

    let error = expect_error(
        probe_connection(&VTubeConfig {
            endpoint: format!("ws://127.0.0.1:{port}/"),
            timing: VTubeTiming {
                connect_timeout: HANG_GUARD,
                probe_timeout: BEYOND_ANY_GUARD,
                ..VTubeTiming::default()
            },
            ..VTubeConfig::default()
        })
        .await,
    );

    assert_eq!(error.user_message().code().name(), "connect_refused");
}
