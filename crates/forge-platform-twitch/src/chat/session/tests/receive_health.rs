use super::*;

const CHAT_TOPIC: &str = "channel.chat.message";

fn health_of(event: &Event) -> ChatReceiveHealth {
    ChatReceiveHealthChanged::from_event(event)
        .expect("a receive health fact must carry its health")
        .health
}

async fn healths_until_chat(events: &mut EventSubscription, text: &str) -> Vec<ChatReceiveHealth> {
    let mut healths = Vec::new();
    let arrived = within_hang_guard(FAKE_WAIT, async {
        loop {
            let event = events.recv().await.expect("the bus must stay open");
            if event.kind == ChatReceiveHealthChanged::KIND {
                healths.push(health_of(&event));
            }
            if event.kind == CHAT_MESSAGE_KIND && event.payload["message"].as_str() == Some(text) {
                return;
            }
        }
    })
    .await;

    assert!(
        arrived.is_ok(),
        "the chat message {text:?} never arrived; saw {healths:?}"
    );
    healths
}

async fn next_health(events: &mut EventSubscription) -> ChatReceiveHealth {
    health_of(&next_event(events, ChatReceiveHealthChanged::KIND).await)
}

fn healths_already_published(events: &mut EventSubscription) -> Vec<ChatReceiveHealth> {
    std::iter::from_fn(|| events.try_recv().expect("the bus must stay readable"))
        .filter(|event| event.kind == ChatReceiveHealthChanged::KIND)
        .map(|event| health_of(&event))
        .collect()
}

#[tokio::test]
async fn receive_turns_healthy_once_when_the_chat_topic_goes_live_and_stays_quiet_after() {
    let api = eventsub_api().await;
    let mut base = FakeEventSub::bind().await;
    let session = spawn_session(&base.url, &api.uri());
    let mut events = session.bus.subscribe();
    let peer = base.accept().await;

    peer.send(welcome_frame("sess-1"));
    peer.send(chat_frame("first", "one"));
    peer.send(chat_frame("second", "two"));

    assert_eq!(
        healths_until_chat(&mut events, "two").await,
        vec![ChatReceiveHealth::Healthy]
    );
}

#[tokio::test]
async fn a_connected_session_whose_chat_topic_failed_never_reports_healthy() {
    let api = eventsub_api_accepting_only(&["channel.follow"]).await;
    let mut base = FakeEventSub::bind().await;
    let session = spawn_session(&base.url, &api.uri());
    let mut events = session.bus.subscribe();
    let peer = base.accept().await;

    peer.send(welcome_frame("sess-1"));
    peer.send(chat_frame("first", "after the pass"));

    assert_eq!(
        healths_until_chat(&mut events, "after the pass").await,
        vec![]
    );
}

#[tokio::test]
async fn a_closed_socket_reports_unhealthy_once_and_the_redialed_session_healthy_again() {
    let mut live = live_session().await;

    live.predecessor.close();
    let redialed = live.base.accept().await;
    redialed.send(welcome_frame("sess-2"));
    redialed.send(chat_frame("again", "after the redial"));

    assert_eq!(
        healths_until_chat(&mut live.events, "after the redial").await,
        vec![ChatReceiveHealth::Unhealthy, ChatReceiveHealth::Healthy]
    );
}

#[tokio::test]
async fn a_predecessor_lost_mid_handover_is_unhealthy_until_the_successor_welcomes() {
    let (mut live, _successor_socket, successor) = overlapping_session().await;

    live.predecessor.close();
    let lost = next_health(&mut live.events).await;
    successor.send(welcome_frame("sess-2"));
    successor.send(chat_frame("after", "on the successor"));

    assert_eq!(
        (
            lost,
            healths_until_chat(&mut live.events, "on the successor").await
        ),
        (
            ChatReceiveHealth::Unhealthy,
            vec![ChatReceiveHealth::Healthy]
        )
    );
}

#[tokio::test]
async fn a_revoked_chat_topic_reports_unhealthy_once_while_the_socket_stays_up() {
    let mut live = live_session().await;

    live.predecessor
        .send(revocation_frame("sub-unknown", CHAT_TOPIC, "user_removed"));
    let revoked = next_health(&mut live.events).await;
    live.predecessor
        .send(chat_frame("later", "still on the socket"));

    assert_eq!(
        (
            revoked,
            healths_until_chat(&mut live.events, "still on the socket").await
        ),
        (ChatReceiveHealth::Unhealthy, vec![])
    );
}

#[tokio::test]
async fn a_shutdown_reports_unhealthy_exactly_once() {
    let mut live = live_session().await;
    let (replacement, _unused) = oneshot::channel();
    let shutdown = std::mem::replace(&mut live.session._shutdown, replacement);

    shutdown
        .send(())
        .expect("the session must be listening for its shutdown");
    within_hang_guard(FAKE_WAIT, &mut live.session.task)
        .await
        .expect("the session must stop on shutdown")
        .expect("the session task must not panic");

    assert_eq!(
        healths_already_published(&mut live.events),
        vec![ChatReceiveHealth::Unhealthy]
    );
}

#[tokio::test]
async fn dropping_a_healthy_session_reports_unhealthy() {
    let mut live = live_session().await;

    live.session.task.abort();

    assert_eq!(
        next_health(&mut live.events).await,
        ChatReceiveHealth::Unhealthy
    );
}
