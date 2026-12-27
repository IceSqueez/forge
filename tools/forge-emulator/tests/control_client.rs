use forge_platform_twitch::vocabulary::event_kinds as twitch_kinds;
use forge_platform_youtube::vocabulary::event_kinds as youtube_kinds;
use rstest::rstest;
use std::time::Duration;

use crate::support;

use forge_emulator::EmulatorError;
use forge_emulator::harness::control::{
    ClientTimeouts, ControlClient, ControlEndpoint, EventFilter, EventStream, Observation,
};
use forge_events::{Event, EventSource};
use forge_server::{WsEnvelope, WsRequest};
use forge_types::ActionId;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
use time::format_description::well_known::Rfc3339;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

static WILDCARD: [EventFilter; 1] = [EventFilter {
    source: None,
    kind: None,
}];

const DEADLINE: Duration = Duration::from_secs(30);
const ABANDON_TIMEOUT: Duration = Duration::from_secs(1);

struct FakeForge {
    endpoint: ControlEndpoint,
    requests: mpsc::UnboundedReceiver<Result<Value, serde_json::Error>>,
    frames: mpsc::UnboundedSender<Option<Message>>,
}

impl FakeForge {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (requests_tx, requests) = mpsc::unbounded_channel();
        let (frames, mut frames_rx) = mpsc::unbounded_channel::<Option<Message>>();
        tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            loop {
                tokio::select! {
                    incoming = socket.next() => match incoming {
                        Some(Ok(Message::Text(text))) => {
                            let _ = requests_tx.send(serde_json::from_str(text.as_str()));
                        }
                        Some(Ok(_)) => {}
                        _ => break,
                    },
                    outgoing = frames_rx.recv() => match outgoing {
                        Some(Some(frame)) => {
                            if socket.send(frame).await.is_err() {
                                break;
                            }
                        }
                        Some(None) | None => {
                            let _ = socket.close(None).await;
                            break;
                        }
                    },
                }
            }
        });
        Self {
            endpoint: ControlEndpoint::loopback(support::LOOPBACK, port).unwrap(),
            requests,
            frames,
        }
    }

    async fn connect(&self, request_timeout: Duration) -> (ControlClient, EventStream) {
        let timeouts = ClientTimeouts {
            connect: DEADLINE,
            request: request_timeout,
        };
        ControlClient::connect(&self.endpoint, timeouts)
            .await
            .unwrap()
    }

    async fn next_request(&mut self) -> Value {
        timeout(DEADLINE, self.requests.recv())
            .await
            .expect("client sent a request in time")
            .expect("fake forge still running")
            .expect("the client sent a JSON frame")
    }

    fn send(&self, frame: Value) {
        self.frames
            .send(Some(Message::Text(frame.to_string().into())))
            .unwrap();
    }

    fn close(&self) {
        self.frames.send(None).unwrap();
    }
}

fn ok_response(request: &Value, fields: Value) -> Value {
    let mut frame = fields;
    frame["id"] = request["id"].clone();
    frame["status"] = json!("ok");
    frame
}

fn error_response(id: Value, code: &str, message: &str) -> Value {
    json!({ "id": id, "status": "error", "error": { "code": code, "message": message } })
}

fn chat_event(text: &str) -> Event {
    Event::new(
        EventSource::Twitch,
        twitch_kinds::CHANNEL_CHAT_MESSAGE,
        json!({ "text": text }),
    )
}

fn push_frame(event: &Event) -> Value {
    let mut envelope = json!({
        "source": event.source,
        "type": event.kind,
        "id": event.id,
        "replay": event.replay,
    });
    if let Some(cause) = event.caused_by {
        envelope["causedBy"] = json!(cause);
    }
    json!({
        "timeStamp": event.timestamp.format(&Rfc3339).unwrap(),
        "event": envelope,
        "data": event.payload,
    })
}

async fn next_observation(stream: &mut EventStream) -> Observation {
    timeout(DEADLINE, stream.next())
        .await
        .expect("observation in time")
        .expect("stream still open")
}

mod authenticate {
    use super::*;

    async fn accepted_exchange() -> (Result<(), EmulatorError>, Value) {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        tokio::join!(client.authenticate("fixture-bearer"), async {
            let request = forge.next_request().await;
            forge.send(ok_response(&request, json!({ "authenticated": true })));
            request
        })
    }

    async fn refused(token: &str) -> EmulatorError {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        let (outcome, ()) = tokio::join!(client.authenticate(token), async {
            let request = forge.next_request().await;
            forge.send(error_response(
                request["id"].clone(),
                "AUTH_FAILED",
                "invalid token",
            ));
        });
        outcome.expect_err("refused token must not authenticate")
    }

    #[tokio::test]
    async fn presents_bearer_token() {
        let (_, request) = accepted_exchange().await;

        assert_eq!(
            (&request["request"], &request["token"]),
            (&json!("auth"), &json!("fixture-bearer"))
        );
    }

    #[tokio::test]
    async fn resolves_on_acceptance() {
        let (outcome, _) = accepted_exchange().await;

        assert!(outcome.is_ok(), "{outcome:?}");
    }

    #[tokio::test]
    async fn maps_refusal_to_auth_refused() {
        let err = refused("fixture-bearer").await;

        assert!(
            matches!(&err, EmulatorError::AuthRefused { message } if message == "invalid token"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn refusal_omits_token() {
        let token = "fixture-bearer-that-must-not-leak";

        let err = refused(token).await;

        assert!(
            !err.to_string().contains(token) && !format!("{err:?}").contains(token),
            "{err:?}"
        );
    }
}

mod request {
    use super::*;

    #[tokio::test]
    async fn refusal_carries_server_error() {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;

        let (outcome, ()) = tokio::join!(client.subscribe(&WILDCARD), async {
            let request = forge.next_request().await;
            forge.send(error_response(
                request["id"].clone(),
                "UNAUTHENTICATED",
                "authentication required",
            ));
        });

        assert!(
            matches!(
                &outcome,
                Err(EmulatorError::Refused { request: "subscribe", code: Some(code), message })
                    if code == "UNAUTHENTICATED" && message == "authentication required"
            ),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn answers_reach_own_callers_when_out_of_order() {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        let stored = chat_event("second request");

        let (subscribed, history, ()) = tokio::join!(
            client.subscribe(&WILDCARD),
            client.recent_events(1),
            async {
                let first = forge.next_request().await;
                let second = forge.next_request().await;
                let (subscribe, get_events) = if first["request"] == "subscribe" {
                    (first, second)
                } else {
                    (second, first)
                };
                forge.send(ok_response(
                    &get_events,
                    json!({ "events": [serde_json::to_value(&stored).unwrap()] }),
                ));
                forge.send(ok_response(&subscribe, json!({ "subscribed": [] })));
            }
        );

        subscribed.expect("subscribe answered");
        let events = history.expect("getEvents answered with its own body");
        assert_eq!(events.iter().map(|e| e.id).collect::<Vec<_>>(), [stored.id]);
    }
}

mod subscribe {
    use super::*;

    #[tokio::test]
    async fn sends_filters_in_server_shape() {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        let filters = [
            EventFilter {
                source: Some(EventSource::YouTube),
                kind: Some(youtube_kinds::CHAT_MESSAGE.to_owned()),
            },
            EventFilter::default(),
        ];

        let (outcome, request) = tokio::join!(client.subscribe(&filters), async {
            let request = forge.next_request().await;
            forge.send(ok_response(&request, json!({ "subscribed": [] })));
            request
        });

        outcome.expect("subscription accepted");
        assert_eq!(
            (&request["request"], &request["events"]),
            (
                &json!("subscribe"),
                &json!([{ "source": "youtube", "type": "youtube.chat.message" }, {}])
            )
        );
    }
}

mod do_action {
    use super::*;

    async fn accepted_exchange(
        action: ActionId,
        args: &Map<String, Value>,
    ) -> (Result<String, EmulatorError>, Value) {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        tokio::join!(client.do_action(action, args), async {
            let request = forge.next_request().await;
            forge.send(ok_response(
                &request,
                json!({ "ok": true, "execution_id": "01K4ZEXECUTION" }),
            ));
            request
        })
    }

    #[tokio::test]
    async fn encodes_server_request() {
        let action = ActionId::new();
        let args = json!({ "user": "лісоруб", "count": 3 })
            .as_object()
            .cloned()
            .unwrap();

        let (_, request) = accepted_exchange(action, &args).await;

        let decoded: WsEnvelope<WsRequest> = serde_json::from_value(request).unwrap();
        assert!(
            matches!(&decoded.inner, WsRequest::DoAction { action_id, args: sent }
                if *action_id == action.to_string() && sent == &Value::Object(args.clone())),
            "{decoded:?}"
        );
    }

    #[tokio::test]
    async fn returns_execution_id() {
        let (outcome, _) = accepted_exchange(ActionId::new(), &Map::new()).await;

        assert_eq!(outcome.expect("action accepted"), "01K4ZEXECUTION");
    }

    #[rstest]
    #[case::missing_id(json!({ "ok": true }))]
    #[case::non_string_id(json!({ "ok": true, "execution_id": 7 }))]
    #[tokio::test]
    async fn rejects_answer(#[case] body: Value) {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        let no_args = Map::new();

        let (outcome, ()) = tokio::join!(client.do_action(ActionId::new(), &no_args), async {
            let request = forge.next_request().await;
            forge.send(ok_response(&request, body));
        });

        assert!(
            matches!(
                outcome,
                Err(EmulatorError::UnexpectedResponse {
                    request: "doAction",
                    ..
                })
            ),
            "{outcome:?}"
        );
    }
}

mod forge_version {
    use super::*;

    async fn answered_exchange() -> (Result<String, EmulatorError>, Value) {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        tokio::join!(client.forge_version(), async {
            let request = forge.next_request().await;
            forge.send(ok_response(
                &request,
                json!({ "version": "0.5.1", "uptime_seconds": 3, "connected_clients": [] }),
            ));
            request
        })
    }

    #[tokio::test]
    async fn sends_get_info() {
        let (_, request) = answered_exchange().await;

        let decoded: WsEnvelope<WsRequest> = serde_json::from_value(request).unwrap();
        assert!(matches!(decoded.inner, WsRequest::GetInfo), "{decoded:?}");
    }

    #[tokio::test]
    async fn returns_reported_version() {
        let (outcome, _) = answered_exchange().await;

        assert_eq!(outcome.expect("version answered"), "0.5.1");
    }

    #[rstest]
    #[case::missing_version(json!({ "uptime_seconds": 3 }))]
    #[case::non_string_version(json!({ "version": 5 }))]
    #[tokio::test]
    async fn rejects_answer(#[case] body: Value) {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;

        let (outcome, ()) = tokio::join!(client.forge_version(), async {
            let request = forge.next_request().await;
            forge.send(ok_response(&request, body));
        });

        assert!(
            matches!(
                outcome,
                Err(EmulatorError::UnexpectedResponse {
                    request: "getInfo",
                    ..
                })
            ),
            "{outcome:?}"
        );
    }
}

mod set_global {
    use super::*;

    #[tokio::test]
    async fn encodes_server_request() {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        let value = json!({ "streak": [1, 2.5, "три"] });

        let (outcome, request) = tokio::join!(client.set_global("mood", &value, true), async {
            let request = forge.next_request().await;
            forge.send(ok_response(&request, json!({ "ok": true })));
            request
        });

        outcome.expect("global accepted");
        let decoded: WsEnvelope<WsRequest> = serde_json::from_value(request).unwrap();
        assert!(
            matches!(&decoded.inner, WsRequest::SetGlobal { name, value: sent, persisted: true }
                if name == "mood" && sent == &value),
            "{decoded:?}"
        );
    }
}

mod recent_events {
    use super::*;

    async fn answered_exchange(stored: &Event) -> (Result<Vec<Event>, EmulatorError>, Value) {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;
        tokio::join!(client.recent_events(7), async {
            let request = forge.next_request().await;
            forge.send(ok_response(
                &request,
                json!({ "events": [serde_json::to_value(stored).unwrap()] }),
            ));
            request
        })
    }

    fn event_without_kind() -> Value {
        let mut stored = serde_json::to_value(chat_event("x")).unwrap();
        stored.as_object_mut().unwrap().remove("kind");
        json!({ "events": [stored] })
    }

    #[tokio::test]
    async fn sends_limit() {
        let (_, request) = answered_exchange(&chat_event("from history")).await;

        assert_eq!(
            (&request["request"], &request["limit"]),
            (&json!("getEvents"), &json!(7))
        );
    }

    #[tokio::test]
    async fn decodes_history_entries() {
        let stored = chat_event("from history");

        let (outcome, _) = answered_exchange(&stored).await;

        let events = outcome.expect("history decodes");
        assert_eq!(events.iter().map(|e| e.id).collect::<Vec<_>>(), [stored.id]);
    }

    #[rstest]
    #[case::missing_events(json!({}))]
    #[case::events_not_list(json!({ "events": {} }))]
    #[case::entry_without_kind(event_without_kind())]
    #[tokio::test]
    async fn rejects_body(#[case] body: Value) {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;

        let (outcome, ()) = tokio::join!(client.recent_events(1), async {
            let request = forge.next_request().await;
            forge.send(ok_response(&request, body));
        });

        assert!(
            matches!(
                outcome,
                Err(EmulatorError::UnexpectedResponse {
                    request: "getEvents",
                    ..
                })
            ),
            "{outcome:?}"
        );
    }
}

mod uncorrelated_error {
    use super::*;

    #[tokio::test]
    async fn answers_single_pending_request() {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(DEADLINE).await;

        let (outcome, ()) = tokio::join!(client.subscribe(&WILDCARD), async {
            forge.next_request().await;
            forge.send(error_response(
                Value::Null,
                "INVALID_PAYLOAD",
                "unknown variant",
            ));
        });

        assert!(
            matches!(
                &outcome,
                Err(EmulatorError::Refused { code: Some(code), .. }) if code == "INVALID_PAYLOAD"
            ),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn answers_none_of_two_pending() {
        let mut forge = FakeForge::start().await;
        let (client, mut events) = forge.connect(DEADLINE).await;

        let (subscribed, version, ()) =
            tokio::join!(client.subscribe(&WILDCARD), client.forge_version(), async {
                let first = forge.next_request().await;
                let second = forge.next_request().await;
                forge.send(error_response(
                    Value::Null,
                    "INVALID_PAYLOAD",
                    "unknown variant",
                ));
                let observation = next_observation(&mut events).await;
                assert!(
                    matches!(observation, Observation::Undecodable { .. }),
                    "{observation:?}"
                );
                for request in [first, second] {
                    forge.send(ok_response(&request, json!({ "version": "1.2.3" })));
                }
            });

        subscribed.unwrap();
        assert_eq!(version.unwrap(), "1.2.3");
    }
}

mod late_answer {
    use super::*;

    #[rstest]
    #[case::correlated(true)]
    #[case::uncorrelated(false)]
    #[tokio::test]
    async fn never_reaches_next_request(#[case] late_answer_is_correlated: bool) {
        let mut forge = FakeForge::start().await;
        let (client, _events) = forge.connect(ABANDON_TIMEOUT).await;
        let stale = chat_event("stale");
        let fresh = chat_event("fresh");

        let (abandoned, abandoned_request) =
            tokio::join!(client.recent_events(1), forge.next_request());
        assert!(
            matches!(
                abandoned,
                Err(EmulatorError::RequestTimeout {
                    request: "getEvents"
                })
            ),
            "{abandoned:?}"
        );

        let (outcome, ()) = tokio::join!(client.recent_events(1), async {
            let next_request = forge.next_request().await;
            if late_answer_is_correlated {
                forge.send(ok_response(
                    &abandoned_request,
                    json!({ "events": [serde_json::to_value(&stale).unwrap()] }),
                ));
            } else {
                forge.send(error_response(Value::Null, "INVALID_PAYLOAD", "stale"));
            }
            forge.send(ok_response(
                &next_request,
                json!({ "events": [serde_json::to_value(&fresh).unwrap()] }),
            ));
        });

        let ids = outcome
            .expect("next request answered")
            .iter()
            .map(|e| e.id)
            .collect::<Vec<_>>();
        assert_eq!(ids, [fresh.id]);
    }
}

mod stream {
    use super::*;

    #[tokio::test]
    async fn keeps_push_order_around_response() {
        let mut forge = FakeForge::start().await;
        let (client, mut events) = forge.connect(DEADLINE).await;
        let before = chat_event("before");
        let after = chat_event("after");

        let (outcome, ()) = tokio::join!(client.subscribe(&WILDCARD), async {
            let request = forge.next_request().await;
            forge.send(push_frame(&before));
            forge.send(json!({ "dropped": 3 }));
            forge.send(ok_response(&request, json!({ "subscribed": [] })));
            forge.send(push_frame(&after));
        });

        outcome.expect("subscribe answered despite interleaved pushes");
        assert!(
            matches!(next_observation(&mut events).await, Observation::Event(e) if e.id == before.id)
        );
        assert!(matches!(
            next_observation(&mut events).await,
            Observation::Dropped(3)
        ));
        assert!(
            matches!(next_observation(&mut events).await, Observation::Event(e) if e.id == after.id)
        );
    }
}

mod server_close {
    use super::*;

    async fn close_during_subscribe() -> (Result<(), EmulatorError>, EventStream) {
        let mut forge = FakeForge::start().await;
        let (client, events) = forge.connect(Duration::from_secs(30)).await;
        let (outcome, ()) = timeout(DEADLINE, async {
            tokio::join!(client.subscribe(&WILDCARD), async {
                forge.next_request().await;
                forge.close();
            })
        })
        .await
        .expect("close is noticed well before the request timeout");
        (outcome, events)
    }

    #[tokio::test]
    async fn fails_pending_request() {
        let (outcome, _events) = close_during_subscribe().await;

        assert!(
            matches!(outcome, Err(EmulatorError::ConnectionClosed)),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn ends_event_stream() {
        let (_, mut events) = close_during_subscribe().await;

        assert!(
            timeout(DEADLINE, events.next())
                .await
                .expect("stream ends in time")
                .is_none()
        );
    }

    #[tokio::test]
    async fn fails_later_requests_without_waiting() {
        let forge = FakeForge::start().await;
        let (client, mut events) = forge.connect(Duration::from_secs(30)).await;
        forge.close();
        assert!(
            timeout(DEADLINE, events.next())
                .await
                .expect("stream ends in time")
                .is_none()
        );

        let outcome = timeout(DEADLINE, client.subscribe(&WILDCARD))
            .await
            .expect("closed client answers immediately");

        assert!(
            matches!(outcome, Err(EmulatorError::ConnectionClosed)),
            "{outcome:?}"
        );
    }
}

mod connect {
    use super::*;

    #[tokio::test]
    async fn fails_on_refused_upgrade() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let _ = stream
                .write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n")
                .await;
        });
        let endpoint = ControlEndpoint::loopback(support::LOOPBACK, port).unwrap();

        let outcome = ControlClient::connect(&endpoint, ClientTimeouts::default()).await;

        assert!(
            matches!(outcome, Err(EmulatorError::Connect { .. })),
            "connect succeeded against a refused upgrade"
        );
    }

    #[tokio::test]
    async fn times_out_on_silent_peer() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let endpoint = ControlEndpoint::loopback(support::LOOPBACK, port).unwrap();
        let timeouts = ClientTimeouts {
            connect: Duration::from_millis(20),
            request: DEADLINE,
        };

        let outcome = ControlClient::connect(&endpoint, timeouts).await;

        assert!(
            matches!(outcome, Err(EmulatorError::ConnectTimeout)),
            "connect did not time out"
        );
        drop(listener);
    }
}
