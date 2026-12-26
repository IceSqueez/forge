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
async fn the_probe_reads_the_version_and_session_flag_out_of_the_api_state_response() {
    let result = probe_against(api_state_response(serde_json::json!({
        "active": true,
        "vTubeStudioVersion": "1.30.1",
        "currentSessionAuthenticated": true,
    })))
    .await
    .unwrap();

    assert_eq!(result.vtube_studio_version, "1.30.1");
    assert!(result.already_authenticated);
}

#[tokio::test]
async fn the_probe_pings_with_an_api_state_request() {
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
async fn a_response_without_the_version_fields_degrades_instead_of_failing() {
    let result = probe_against(api_state_response(serde_json::json!({})))
        .await
        .unwrap();

    assert_eq!(result.vtube_studio_version, "unknown");
    assert!(!result.already_authenticated);
}

#[tokio::test]
async fn a_reply_of_another_message_type_is_rejected_and_names_what_arrived() {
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
async fn a_peer_that_answers_with_non_json_text_is_rejected_without_panicking() {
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
async fn a_port_that_drops_every_connection_reports_the_connect_failure_rather_than_waiting_out_the_timeout()
 {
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
async fn a_peer_that_never_answers_ends_in_a_timeout_at_the_probe_budget() {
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

#[test]
fn the_default_probe_budget_is_shorter_than_the_connect_budget() {
    let timing = VTubeTiming::default();

    assert!(timing.probe_timeout < timing.connect_timeout);
}

#[tokio::test]
async fn a_stalled_upgrade_ends_at_whichever_budget_is_shorter() {
    for (case, connect_timeout, probe_timeout, connect_ran_out) in [
        ("connect budget first", SHORT_BUDGET, HANG_GUARD, true),
        ("probe budget first", BEYOND_ANY_GUARD, SHORT_BUDGET, false),
    ] {
        let (listener, port) = bind_loopback().await;

        let error = expect_error(
            probe_connection(&VTubeConfig {
                endpoint: format!("ws://127.0.0.1:{port}/"),
                timing: VTubeTiming {
                    connect_timeout,
                    probe_timeout,
                    ..VTubeTiming::default()
                },
                ..VTubeConfig::default()
            })
            .await,
        );

        drop(listener);
        assert_eq!(
            matches!(&error, VTubeError::Connect { detail, .. } if *detail == VTubeError::Timeout.to_string()),
            connect_ran_out,
            "{case}: {error:?}"
        );
        assert_eq!(
            matches!(error, VTubeError::Timeout),
            !connect_ran_out,
            "{case}"
        );
    }
}

#[tokio::test]
async fn a_probe_reports_why_the_dial_failed() {
    let (refusing, refused_port) = bind_loopback().await;
    drop(refusing);
    let (stalling, stalled_port) = bind_loopback().await;

    for (case, port, connect_timeout, expected) in [
        (
            "nothing listening",
            refused_port,
            HANG_GUARD,
            "connect_refused",
        ),
        (
            "upgrade never answered",
            stalled_port,
            SHORT_BUDGET,
            "unreachable",
        ),
    ] {
        let error = expect_error(
            probe_connection(&VTubeConfig {
                endpoint: format!("ws://127.0.0.1:{port}/"),
                timing: VTubeTiming {
                    connect_timeout,
                    probe_timeout: BEYOND_ANY_GUARD,
                    ..VTubeTiming::default()
                },
                ..VTubeConfig::default()
            })
            .await,
        );

        assert_eq!(error.user_message().code().name(), expected, "{case}");
    }
    drop(stalling);
}
