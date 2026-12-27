use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use forge_events::{ChatReceiveHealth, ChatReceiveHealthChanged};

use super::*;

const PING_EVERY: StdDuration = StdDuration::from_millis(10);
const SILENCE_BOUND: StdDuration = StdDuration::from_millis(50);
const ANSWERED_PONG_BOUND: StdDuration = StdDuration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Received {
    Health(ChatReceiveHealth),
    Chat(String),
}

fn chat_frame(text: &str) -> String {
    serde_json::json!({
        "event": "App\\Events\\ChatMessageEvent",
        "channel": "chatrooms.4242.v2",
        "data": serde_json::json!({
            "id": format!("msg-{text}"),
            "chatroom_id": 4242,
            "content": text,
            "type": "message",
            "sender": {
                "id": 99,
                "username": "viewer",
                "slug": "viewer",
                "identity": { "color": "#FF0000", "badges": [] }
            }
        })
        .to_string()
    })
    .to_string()
}

fn link_text(link: usize) -> String {
    format!("link {link}")
}

fn received(event: &Event) -> Option<Received> {
    if event.kind == ChatReceiveHealthChanged::KIND {
        return Some(Received::Health(
            ChatReceiveHealthChanged::from_event(event)
                .expect("a receive health fact must carry its health")
                .health,
        ));
    }
    (event.kind == event_kinds::CHAT_MESSAGE_SENT)
        .then(|| Received::Chat(event.payload["content"].as_str().unwrap().to_owned()))
}

async fn received_until_chat(stream: &mut EventSubscription, text: &str) -> Vec<Received> {
    let mut seen = Vec::new();
    let arrived = tokio::time::timeout(BANNED_STEP_DEADLINE, async {
        loop {
            let Some(item) = received(&stream.recv().await.unwrap()) else {
                continue;
            };
            let done = item == Received::Chat(text.to_owned());
            seen.push(item);
            if done {
                return;
            }
        }
    })
    .await;
    assert!(arrived.is_ok(), "{text:?} never arrived; saw {seen:?}");
    seen
}

async fn next_health(stream: &mut EventSubscription) -> ChatReceiveHealth {
    tokio::time::timeout(BANNED_STEP_DEADLINE, async {
        loop {
            if let Some(Received::Health(health)) = received(&stream.recv().await.unwrap()) {
                return health;
            }
        }
    })
    .await
    .unwrap()
}

fn healths_already_published(stream: &mut EventSubscription) -> Vec<ChatReceiveHealth> {
    std::iter::from_fn(|| stream.try_recv().unwrap())
        .filter_map(|event| match received(&event) {
            Some(Received::Health(health)) => Some(health),
            _ => None,
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FirstLink {
    Holds,
    Drops,
}

async fn read_subscribe(ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) {
    while let Some(Ok(message)) = ws.next().await {
        if matches!(message, Message::Text(_)) {
            return;
        }
    }
}

async fn pusher_peer_chatting_on_every_link(first: FirstLink) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut accepted = 0_usize;
        while let Ok((stream, _)) = listener.accept().await {
            accepted += 1;
            let link = accepted;
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                read_subscribe(&mut ws).await;
                ws.send(Message::Text(subscription_ack().into()))
                    .await
                    .unwrap();
                ws.send(Message::Text(chat_frame(&link_text(link)).into()))
                    .await
                    .unwrap();
                if link == 1 && first == FirstLink::Drops {
                    return;
                }
                while let Some(Ok(_)) = ws.next().await {}
            });
        }
    });
    format!("ws://{socket_addr}/app")
}

async fn platform_chatting_on_every_link(
    first: FirstLink,
    timing: PusherTiming,
) -> (KickPlatform, wiremock::MockServer) {
    platform_on_socket_timed(
        pusher_peer_chatting_on_every_link(first).await,
        crate::test_support::MemoryBanLedger::shared(),
        timing,
    )
    .await
}

fn redialling_at_once() -> PusherTiming {
    PusherTiming {
        reconnect_backoff_base: REDIAL_BACKOFF,
        reconnect_backoff_cap: REDIAL_BACKOFF,
        ..PusherTiming::default()
    }
}

fn never_redialling() -> PusherTiming {
    PusherTiming {
        reconnect_backoff_base: BEYOND_ANY_GUARD,
        reconnect_backoff_cap: BEYOND_ANY_GUARD,
        ..PusherTiming::default()
    }
}

#[tokio::test]
async fn turns_healthy_on_ack_before_first_chat_line() {
    let (platform, _server) =
        platform_chatting_on_every_link(FirstLink::Holds, PusherTiming::default()).await;
    let mut stream = platform.events();
    platform.connect().await.unwrap();

    let seen = received_until_chat(&mut stream, &link_text(1)).await;
    platform.disconnect().await.unwrap();

    assert_eq!(
        seen,
        vec![
            Received::Health(ChatReceiveHealth::Healthy),
            Received::Chat(link_text(1)),
        ]
    );
}

#[tokio::test]
async fn lost_session_reports_unhealthy_until_redialled_session() {
    let (platform, _server) =
        platform_chatting_on_every_link(FirstLink::Drops, redialling_at_once()).await;
    let mut stream = platform.events();
    platform.connect().await.unwrap();

    let seen = received_until_chat(&mut stream, &link_text(2)).await;
    platform.disconnect().await.unwrap();

    assert_eq!(
        seen,
        vec![
            Received::Health(ChatReceiveHealth::Healthy),
            Received::Chat(link_text(1)),
            Received::Health(ChatReceiveHealth::Unhealthy),
            Received::Health(ChatReceiveHealth::Healthy),
            Received::Chat(link_text(2)),
        ]
    );
}

#[tokio::test]
async fn disconnect_after_lost_session_reports_nothing_more() {
    let (platform, _server) =
        platform_chatting_on_every_link(FirstLink::Drops, never_redialling()).await;
    let mut stream = platform.events();
    platform.connect().await.unwrap();
    received_until_chat(&mut stream, &link_text(1)).await;
    let lost = next_health(&mut stream).await;

    platform.disconnect().await.unwrap();

    assert_eq!(
        (lost, healths_already_published(&mut stream)),
        (ChatReceiveHealth::Unhealthy, vec![])
    );
}

#[tokio::test]
async fn disconnect_of_healthy_session_reports_unhealthy_once() {
    let (platform, _server) =
        platform_chatting_on_every_link(FirstLink::Holds, PusherTiming::default()).await;
    let mut stream = platform.events();
    platform.connect().await.unwrap();
    received_until_chat(&mut stream, &link_text(1)).await;

    platform.disconnect().await.unwrap();

    assert_eq!(
        healths_already_published(&mut stream),
        vec![ChatReceiveHealth::Unhealthy]
    );
}

#[tokio::test]
async fn replaced_session_reports_unhealthy_then_healthy() {
    let (platform, _server) =
        platform_chatting_on_every_link(FirstLink::Holds, PusherTiming::default()).await;
    let mut stream = platform.events();
    platform.connect().await.unwrap();
    received_until_chat(&mut stream, &link_text(1)).await;

    platform.connect().await.unwrap();
    let seen = received_until_chat(&mut stream, &link_text(2)).await;
    platform.disconnect().await.unwrap();

    assert_eq!(
        seen,
        vec![
            Received::Health(ChatReceiveHealth::Unhealthy),
            Received::Health(ChatReceiveHealth::Healthy),
            Received::Chat(link_text(2)),
        ]
    );
}

mod keepalive {
    use super::*;

    fn is_ping(message: &Message) -> bool {
        matches!(message, Message::Text(text) if text.contains(crate::pusher::protocol::PING))
    }

    fn pong_frame() -> String {
        serde_json::json!({ "event": crate::pusher::protocol::PONG, "data": "{}" }).to_string()
    }

    async fn pusher_peer_silent_after_the_ack() -> (String, tokio::sync::mpsc::UnboundedReceiver<()>)
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        let (pinged_tx, pinged_rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut links = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                let pinged = pinged_tx.clone();
                links.push(tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    read_subscribe(&mut ws).await;
                    ws.send(Message::Text(subscription_ack().into()))
                        .await
                        .unwrap();
                    while let Some(Ok(message)) = ws.next().await {
                        if is_ping(&message) {
                            #[expect(
                                clippy::let_underscore_must_use,
                                reason = "the receiver may already be gone"
                            )]
                            let _ = pinged.send(());
                        }
                    }
                }));
            }
        });
        (format!("ws://{socket_addr}/app"), pinged_rx)
    }

    #[tokio::test]
    async fn unanswered_ping_loses_session_unexpectedly() {
        let (socket_base, mut pinged) = pusher_peer_silent_after_the_ack().await;
        let (platform, _server) = platform_on_socket_timed(
            socket_base,
            crate::test_support::MemoryBanLedger::shared(),
            PusherTiming {
                ping_interval: PING_EVERY,
                pong_timeout: SILENCE_BOUND,
                ..never_redialling()
            },
        )
        .await;
        let mut stream = platform.events();
        platform.connect().await.unwrap();
        await_link_state(&mut stream, "connected").await;

        let left = next_link_announcement(&mut stream).await;
        let was_pinged = tokio::time::timeout(BANNED_STEP_DEADLINE, pinged.recv())
            .await
            .is_ok_and(|ping| ping.is_some());
        platform.disconnect().await.unwrap();

        assert_eq!(
            (left, was_pinged),
            (("reconnecting".to_owned(), Some(false)), true)
        );
    }

    async fn pusher_peer_answering_pings_for(
        span: StdDuration,
    ) -> (String, Arc<tokio::sync::Notify>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket_addr = listener.local_addr().unwrap();
        let outlasted = Arc::new(tokio::sync::Notify::new());
        let signal = Arc::clone(&outlasted);
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            read_subscribe(&mut ws).await;
            ws.send(Message::Text(subscription_ack().into()))
                .await
                .unwrap();
            let mut first_ping = None;
            while let Some(Ok(message)) = ws.next().await {
                if !is_ping(&message) {
                    continue;
                }
                let first = *first_ping.get_or_insert_with(tokio::time::Instant::now);
                if ws.send(Message::Text(pong_frame().into())).await.is_err() {
                    return;
                }
                if first.elapsed() > span {
                    signal.notify_one();
                }
            }
        });
        (format!("ws://{socket_addr}/app"), outlasted)
    }

    #[tokio::test]
    async fn answered_pings_keep_session_past_pong_bound() {
        let (socket_base, outlasted) =
            pusher_peer_answering_pings_for(ANSWERED_PONG_BOUND * 2).await;
        let (platform, _server) = platform_on_socket_timed(
            socket_base,
            crate::test_support::MemoryBanLedger::shared(),
            PusherTiming {
                ping_interval: PING_EVERY,
                pong_timeout: ANSWERED_PONG_BOUND,
                ..never_redialling()
            },
        )
        .await;
        let mut stream = platform.events();
        platform.connect().await.unwrap();
        await_link_state(&mut stream, "connected").await;

        tokio::time::timeout(BANNED_STEP_DEADLINE, outlasted.notified())
            .await
            .unwrap();
        let left = published_link_announcements(&mut stream);
        platform.disconnect().await.unwrap();

        assert_eq!(left, vec![]);
    }
}
