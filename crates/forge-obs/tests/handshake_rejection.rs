#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]
mod common;

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use common::{bind_loopback, settle_until};
use forge_events::{ConnectionState, test_support::ForwardingPublisher};
use forge_events::{Event, EventPublisher};
use forge_obs::{ObsClient, ObsError};
use futures_util::{SinkExt, StreamExt};
use rstest::rstest;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

const AUTHENTICATION_FAILED: u16 = 4009;
const SESSION_INVALIDATED: u16 = 4011;
const POLICY_VIOLATION: u16 = 1008;

const PROBE_PASSWORD: &str = "obs-handshake-secret-9z8y7x";

const AUTH_FAILED_KIND: &str = "obs.connection.auth_failed";

const SUPERVISOR_BUDGET: Duration = Duration::from_secs(30);

async fn serve_one_close_frame(listener: TcpListener, code: u16, reason: &'static str) {
    serve_one_gated_close_frame(listener, code, reason, None).await;
}

async fn serve_one_gated_close_frame(
    listener: TcpListener,
    code: u16,
    reason: &'static str,
    gate: Option<oneshot::Receiver<()>>,
) {
    let Ok((stream, _)) = listener.accept().await else {
        return;
    };
    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    if let Some(gate) = gate
        && gate.await.is_err()
    {
        return;
    }
    let frame = CloseFrame {
        code: CloseCode::from(code),
        reason: reason.into(),
    };
    if socket.send(Message::Close(Some(frame))).await.is_err() {
        return;
    }
    while let Some(Ok(_)) = socket.next().await {}
}

async fn received_through_the_auth_failure<T>(
    rx: &mut mpsc::UnboundedReceiver<T>,
    kind_of: impl Fn(&T) -> &str,
) -> Vec<T> {
    let collect = async {
        let mut received = Vec::new();
        loop {
            let next = rx
                .recv()
                .await
                .expect("the publisher channel closed before the auth failure");
            let reached_auth_failure = kind_of(&next) == AUTH_FAILED_KIND;
            received.push(next);
            if reached_auth_failure {
                return received;
            }
        }
    };
    tokio::time::timeout(SUPERVISOR_BUDGET, collect)
        .await
        .expect("a rejected password never produced an auth failure")
}

async fn probe_against_closing_server(code: u16, reason: &'static str, password: &str) -> ObsError {
    let (listener, port) = bind_loopback().await;
    let server = tokio::spawn(serve_one_close_frame(listener, code, reason));
    let outcome =
        forge_obs::probe_connection(&forge_obs::ObsEndpoint::new("127.0.0.1", port, password))
            .await;
    server.abort();
    match outcome {
        Err(e) => e,
        Ok(_) => panic!("the probe completed a handshake against a peer that only closes"),
    }
}

async fn probe_error_against(server: fn(TcpListener) -> tokio::task::JoinHandle<()>) -> ObsError {
    let (listener, port) = bind_loopback().await;
    let server = server(listener);
    let outcome = forge_obs::probe_connection(&forge_obs::ObsEndpoint::new(
        "127.0.0.1",
        port,
        PROBE_PASSWORD,
    ))
    .await;
    server.abort();
    match outcome {
        Err(e) => e,
        Ok(_) => panic!("the probe completed a handshake against a failing peer"),
    }
}

fn closing_peer(listener: TcpListener) -> tokio::task::JoinHandle<()> {
    tokio::spawn(serve_one_close_frame(
        listener,
        SESSION_INVALIDATED,
        "closed by the test peer",
    ))
}

fn dropping_peer(listener: TcpListener) -> tokio::task::JoinHandle<()> {
    tokio::spawn(serve_accept_then_reset(listener))
}

struct StateProbePublisher {
    client: Arc<OnceLock<Arc<ObsClient>>>,
    tx: mpsc::UnboundedSender<(String, Option<ConnectionState>)>,
}

impl EventPublisher for StateProbePublisher {
    fn publish(&self, event: Event) {
        let state = self.client.get().map(|c| c.connection_state());
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self.tx.send((event.kind, state));
    }
}

async fn serve_a_second_hello_instead_of_identified(listener: TcpListener) {
    let Ok((stream, _)) = listener.accept().await else {
        return;
    };
    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    let hello = r#"{"op":0,"d":{"obsWebSocketVersion":"5.5.0","rpcVersion":1}}"#;
    if socket.send(Message::text(hello)).await.is_err() {
        return;
    }
    while let Some(Ok(message)) = socket.next().await {
        if matches!(message, Message::Text(_)) {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the client may already be gone"
            )]
            let _ = socket.send(Message::text(hello)).await;
            return;
        }
    }
}

async fn serve_plain_http_answer(listener: TcpListener) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Ok((mut stream, _)) = listener.accept().await else {
        return;
    };
    let mut request = [0_u8; 1024];
    if stream.read(&mut request).await.is_err() {
        return;
    }
    let answer = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the client may already be gone"
    )]
    let _ = stream.write_all(answer.as_bytes()).await;
}

async fn serve_accept_then_reset(listener: TcpListener) {
    let Ok((stream, _)) = listener.accept().await else {
        return;
    };
    drop(stream);
}

async fn recorded_failure_code(port: u16) -> String {
    use forge_platform_core::BuiltinStatus;
    let client = forge_obs::ObsClient::connect(
        forge_obs::ObsConnectConfig {
            endpoint: forge_obs::ObsEndpoint::parse(&format!("127.0.0.1:{port}"), "wrong-password")
                .unwrap(),
            timing: forge_obs::ObsTiming::default(),
        },
        Arc::new(forge_events::test_support::NullPublisher),
    )
    .await
    .unwrap();
    client.set_auto_reconnect(false);
    settle_until("a connect failure was recorded", || {
        client.connect_failure().is_some()
    })
    .await;
    client
        .connect_failure()
        .map(|failure| failure.code().name().to_owned())
        .unwrap()
}

fn auth_closing_peer(listener: TcpListener) -> tokio::task::JoinHandle<()> {
    tokio::spawn(serve_one_close_frame(
        listener,
        AUTHENTICATION_FAILED,
        "authentication failed",
    ))
}

fn second_hello_peer(listener: TcpListener) -> tokio::task::JoinHandle<()> {
    tokio::spawn(serve_a_second_hello_instead_of_identified(listener))
}

fn plain_http_peer(listener: TcpListener) -> tokio::task::JoinHandle<()> {
    tokio::spawn(serve_plain_http_answer(listener))
}

mod probe_connection {
    use super::*;

    #[rstest]
    #[case::authentication_failed(AUTHENTICATION_FAILED, true)]
    #[case::session_invalidated(SESSION_INVALIDATED, false)]
    #[case::policy_violation(POLICY_VIOLATION, false)]
    #[tokio::test]
    async fn reports_authentication_only_for_auth_close_code(
        #[case] code: u16,
        #[case] expected_auth: bool,
    ) {
        let error = probe_against_closing_server(code, "closed by the test peer", "").await;

        assert_eq!(
            matches!(error, ObsError::Authentication),
            expected_auth,
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn keeps_close_reason_in_connect_error() {
        let error =
            probe_against_closing_server(SESSION_INVALIDATED, "session invalidated by kick", "")
                .await;
        let ObsError::Connect(detail) = &error else {
            panic!("expected a connect failure, got {error:?}");
        };
        assert!(
            detail.contains("session invalidated by kick"),
            "the underlying cause was dropped from: {detail}"
        );
    }

    #[rstest]
    #[case::close_frame(closing_peer)]
    #[case::dropped_socket(dropping_peer)]
    #[tokio::test]
    async fn error_omits_password(#[case] server: fn(TcpListener) -> tokio::task::JoinHandle<()>) {
        let error = probe_error_against(server).await;

        assert!(
            !format!("{error} {error:?}").contains(PROBE_PASSWORD),
            "the probe error leaked the password: {error}"
        );
    }
}

mod supervisor {
    use super::*;

    #[tokio::test]
    async fn publishes_auth_failed_when_password_rejected() {
        let (listener, port) = bind_loopback().await;
        let server = tokio::spawn(serve_one_close_frame(
            listener,
            AUTHENTICATION_FAILED,
            "authentication failed",
        ));
        let (tx, mut rx) = mpsc::unbounded_channel();

        let client = forge_obs::ObsClient::connect(
            forge_obs::ObsConnectConfig {
                endpoint: forge_obs::ObsEndpoint::parse(
                    &format!("127.0.0.1:{port}"),
                    "wrong-password",
                )
                .unwrap(),
                timing: forge_obs::ObsTiming::default(),
            },
            Arc::new(ForwardingPublisher(tx)),
        )
        .await
        .unwrap();

        let events = received_through_the_auth_failure(&mut rx, |event| event.kind.as_str()).await;

        server.abort();
        drop(client);

        assert_eq!(
            events.last().map(|event| event.kind.as_str()),
            Some(AUTH_FAILED_KIND)
        );
    }

    #[tokio::test]
    async fn stores_disconnected_before_publishing_auth_failure() {
        let (listener, port) = bind_loopback().await;
        let (gate_tx, gate_rx) = oneshot::channel();
        let server = tokio::spawn(serve_one_gated_close_frame(
            listener,
            AUTHENTICATION_FAILED,
            "authentication failed",
            Some(gate_rx),
        ));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let slot: Arc<OnceLock<Arc<ObsClient>>> = Arc::new(OnceLock::new());

        let client = Arc::new(
            forge_obs::ObsClient::connect(
                forge_obs::ObsConnectConfig {
                    endpoint: forge_obs::ObsEndpoint::parse(
                        &format!("127.0.0.1:{port}"),
                        "wrong-password",
                    )
                    .unwrap(),
                    timing: forge_obs::ObsTiming::default(),
                },
                Arc::new(StateProbePublisher {
                    client: Arc::clone(&slot),
                    tx,
                }),
            )
            .await
            .unwrap(),
        );
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the slot is filled at most once"
        )]
        let _ = slot.set(Arc::clone(&client));
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = gate_tx.send(());

        let observed = received_through_the_auth_failure(&mut rx, |entry| entry.0.as_str()).await;

        server.abort();
        drop(client);

        for (kind, state_at_publish) in &observed {
            assert_eq!(
                *state_at_publish,
                Some(ConnectionState::Disconnected),
                "{kind} was published before the rejection was stored"
            );
        }
    }
}

mod connect_failure {
    use super::*;

    #[rstest]
    #[case::auth_close_code(auth_closing_peer, "password_rejected")]
    #[case::other_close_code(closing_peer, "connect_failed")]
    #[case::second_hello(second_hello_peer, "password_rejected")]
    #[case::plain_http(plain_http_peer, "connect_failed")]
    #[case::accept_then_reset(dropping_peer, "unreachable")]
    #[tokio::test]
    async fn records_code(
        #[case] server: fn(TcpListener) -> tokio::task::JoinHandle<()>,
        #[case] expected: &str,
    ) {
        let (listener, port) = bind_loopback().await;
        let server = server(listener);

        let code = recorded_failure_code(port).await;
        server.abort();

        assert_eq!(code, expected);
    }
}
