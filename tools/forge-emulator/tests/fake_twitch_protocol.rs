use forge_platform_twitch::vocabulary::topics;
use std::time::Duration;

use crate::support;

fn owner() -> String {
    forge_emulator::fixture::TwitchAccount::default().user_id
}

use support::http_status;

use forge_emulator::EmulatorError;
use forge_emulator::fakes::twitch::{
    CredentialCheck, FakeGoal, FakeTwitch, FakeTwitchConfig, TAP_SENTINEL_PATH, Viewer, ViewerBadge,
};
use forge_emulator::fixture::TwitchAccount;
use futures_util::StreamExt;
use rstest::rstest;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const DEADLINE: Duration = Duration::from_secs(30);
const CHAT: &str = topics::CHANNEL_CHAT_MESSAGE;

fn config() -> FakeTwitchConfig {
    FakeTwitchConfig::for_account(&TwitchAccount::default())
}

async fn start() -> FakeTwitch {
    FakeTwitch::start(config()).await.unwrap()
}

async fn next_frame(socket: &mut Socket) -> Value {
    loop {
        let message = timeout(DEADLINE, socket.next())
            .await
            .expect("frame in time")
            .expect("socket open")
            .expect("readable frame");
        if let Message::Text(text) = message {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

async fn connect_to(url: &str) -> (Socket, String) {
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let welcome = next_frame(&mut socket).await;
    assert_eq!(welcome["metadata"]["message_type"], "session_welcome");
    let session_id = welcome["payload"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (socket, session_id)
}

fn subscription_body(subscription_type: &str, session_id: &str) -> Value {
    json!({
        "type": subscription_type,
        "version": "1",
        "condition": { "broadcaster_user_id": owner(), "user_id": owner() },
        "transport": { "method": "websocket", "session_id": session_id },
    })
}

async fn post_json(fake: &FakeTwitch, path: &str, body: &Value) -> (u16, Value) {
    let response = support::twitch_authorized(
        &reqwest::Client::new(),
        reqwest::Method::POST,
        format!("{}{path}", fake.api_base_url()),
    )
    .json(body)
    .send()
    .await
    .unwrap();
    let status = response.status().as_u16();
    (status, response.json().await.unwrap())
}

async fn subscribe(fake: &FakeTwitch, subscription_type: &str, session_id: &str) -> (u16, Value) {
    post_json(
        fake,
        "/helix/eventsub/subscriptions",
        &subscription_body(subscription_type, session_id),
    )
    .await
}

async fn post_whisper(fake: &FakeTwitch, from: &str, to: &str, body: &Value) -> u16 {
    let url = format!(
        "{}/helix/whispers?from_user_id={from}&to_user_id={to}",
        fake.api_base_url()
    );
    support::twitch_authorized(&reqwest::Client::new(), reqwest::Method::POST, url)
        .json(body)
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}
const VIEWER: &str = "200000042";

fn ban_event(user_id: &str, login: &str, ends_at: Option<&str>) -> Value {
    json!({
        "user_id": user_id,
        "user_login": login,
        "user_name": login.to_uppercase(),
        "broadcaster_user_id": owner(),
        "broadcaster_user_login": "streamer",
        "broadcaster_user_name": "streamer",
        "moderator_user_id": "300000001",
        "moderator_user_login": "modbot",
        "moderator_user_name": "ModBot",
        "reason": "spam",
        "banned_at": "2026-10-06T10:00:00Z",
        "ends_at": ends_at,
        "is_permanent": ends_at.is_none(),
    })
}

async fn fake_with_bans(events: &[(&str, Value)]) -> (FakeTwitch, Socket) {
    let fake = start().await;
    let (socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
    subscribe(&fake, topics::CHANNEL_BAN, &session_id).await;
    subscribe(&fake, topics::CHANNEL_UNBAN, &session_id).await;
    for (subscription_type, event) in events {
        fake.inject_notification(subscription_type, event.clone())
            .await
            .unwrap();
    }
    (fake, socket)
}

async fn get_banned(fake: &FakeTwitch, query: &str) -> (reqwest::StatusCode, Value) {
    let url = format!("{}/helix/moderation/banned{query}", fake.api_base_url());
    let response = support::twitch_authorized(&reqwest::Client::new(), reqwest::Method::GET, url)
        .send()
        .await
        .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap())
}

async fn delete_ban(fake: &FakeTwitch, query: &str) -> (reqwest::StatusCode, String) {
    let url = format!("{}/helix/moderation/bans{query}", fake.api_base_url());
    let response =
        support::twitch_authorized(&reqwest::Client::new(), reqwest::Method::DELETE, url)
            .send()
            .await
            .unwrap();
    let status = response.status();
    (status, response.text().await.unwrap())
}

fn banned_ids(body: &Value) -> Vec<&str> {
    body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["user_id"].as_str().unwrap())
        .collect()
}

async fn get_json(fake: &FakeTwitch, path_and_query: &str) -> (reqwest::StatusCode, Value) {
    let url = format!("{}{path_and_query}", fake.api_base_url());
    let response = support::twitch_authorized(&reqwest::Client::new(), reqwest::Method::GET, url)
        .send()
        .await
        .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap())
}

fn ids_of(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

async fn closes_within_deadline(socket: &mut Socket) -> bool {
    timeout(DEADLINE, async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {}
            }
        }
    })
    .await
    .is_ok()
}

mod config {
    use super::*;

    #[tokio::test]
    async fn refuses_zero_keepalive_interval_before_listening() {
        let mut config = config();
        config.keepalive_interval = Duration::ZERO;

        let refusal = FakeTwitch::start(config).await;

        assert!(
            matches!(refusal, Err(EmulatorError::InvalidFakeConfig { .. })),
            "got {:?}",
            refusal.err()
        );
    }
}

mod welcome {
    use super::*;

    #[tokio::test]
    async fn names_session_ledger_records_live() {
        let fake = start().await;

        let (mut socket, _) = tokio_tungstenite::connect_async(fake.eventsub_ws_url())
            .await
            .unwrap();
        let welcome = next_frame(&mut socket).await;

        let session_id = welcome["payload"]["session"]["id"].as_str().unwrap();
        let ledger = fake.ledger();
        assert!(
            ledger
                .live_sessions()
                .any(|session| session.id == session_id && session.reconnected_from.is_none()),
            "welcomed session missing from {:?}",
            ledger.sessions
        );
    }
}

mod keepalive {
    use super::*;

    #[tokio::test]
    async fn sent_repeatedly_after_welcome() {
        let mut config = config();
        config.keepalive_interval = Duration::from_millis(20);
        let fake = FakeTwitch::start(config).await.unwrap();

        let (mut socket, _) = connect_to(fake.eventsub_ws_url()).await;

        let types = [
            next_frame(&mut socket).await["metadata"]["message_type"].clone(),
            next_frame(&mut socket).await["metadata"]["message_type"].clone(),
        ];
        assert_eq!(
            types,
            [json!("session_keepalive"), json!("session_keepalive")]
        );
    }
}

mod subscribe {
    use super::*;

    #[tokio::test]
    async fn answers_accepted_with_created_subscription() {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;

        let (status, body) = subscribe(&fake, CHAT, &session_id).await;

        let created = &body["data"][0];
        assert_eq!(
            (
                status,
                created["type"].as_str(),
                created["transport"]["session_id"].as_str()
            ),
            (http_status::ACCEPTED, Some(CHAT), Some(session_id.as_str()))
        );
    }

    #[tokio::test]
    async fn records_condition() {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;

        let (_, body) = subscribe(&fake, CHAT, &session_id).await;

        let ledger = fake.ledger();
        let [recorded] = ledger.subscriptions.as_slice() else {
            panic!("expected one subscription: {:?}", ledger.subscriptions);
        };
        assert_eq!(
            (
                body["data"][0]["id"].as_str(),
                recorded.session_id.as_str(),
                recorded.subscription_type.as_str(),
                &recorded.condition
            ),
            (
                Some(recorded.id.as_str()),
                session_id.as_str(),
                CHAT,
                &subscription_body(CHAT, &session_id)["condition"]
            )
        );
    }

    async fn post_with_credentials(
        fake: &FakeTwitch,
        session_id: &str,
        authorization: Option<String>,
        client_id: Option<String>,
    ) -> u16 {
        let mut request = reqwest::Client::new()
            .post(format!(
                "{}/helix/eventsub/subscriptions",
                fake.api_base_url()
            ))
            .json(&subscription_body(CHAT, session_id));
        if let Some(authorization) = authorization {
            request = request.header("Authorization", authorization);
        }
        if let Some(client_id) = client_id {
            request = request.header("Client-Id", client_id);
        }
        request.send().await.unwrap().status().as_u16()
    }

    fn bearer() -> String {
        format!("Bearer {}", TwitchAccount::default().access_token)
    }

    fn client_id() -> String {
        TwitchAccount::default().client_id
    }

    #[rstest]
    #[case::no_authorization(None, Some(client_id()), CredentialCheck::MissingBearer)]
    #[case::no_bearer_scheme(
        Some(TwitchAccount::default().access_token),
        Some(client_id()),
        CredentialCheck::MissingBearer
    )]
    #[case::wrong_bearer(
        Some("Bearer some-other-token".to_owned()),
        Some(client_id()),
        CredentialCheck::WrongBearer
    )]
    #[case::no_client_id(Some(bearer()), None, CredentialCheck::MissingClientId)]
    #[case::wrong_client_id(
        Some(bearer()),
        Some("otherclientid".to_owned()),
        CredentialCheck::WrongClientId
    )]
    #[tokio::test]
    async fn refuses_credentials_unauthorized(
        #[case] authorization: Option<String>,
        #[case] client_id: Option<String>,
        #[case] expected: CredentialCheck,
    ) {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;

        let status = post_with_credentials(&fake, &session_id, authorization, client_id).await;

        assert_eq!(
            (status, fake.ledger().requests[0].credentials),
            (http_status::UNAUTHORIZED, expected)
        );
    }

    #[tokio::test]
    async fn creates_no_subscription_on_refused_credentials() {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;

        post_with_credentials(
            &fake,
            &session_id,
            Some("Bearer some-other-token".to_owned()),
            Some(client_id()),
        )
        .await;

        assert!(fake.ledger().subscriptions.is_empty());
    }

    #[tokio::test]
    async fn answers_conflict_for_repeat_on_one_session() {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;

        subscribe(&fake, CHAT, &session_id).await;
        let (status, _) = subscribe(&fake, CHAT, &session_id).await;

        assert_eq!(
            (status, fake.ledger().subscriptions.len()),
            (http_status::CONFLICT, 1)
        );
    }
}

mod helix {
    use super::*;

    const SUBSCRIPTIONS: &str = "/helix/eventsub/subscriptions";

    #[rstest]
    #[case::not_object(|_: &str| (SUBSCRIPTIONS, json!("not an object")))]
    #[case::no_type(|session_id: &str| {
        let mut body = subscription_body(CHAT, session_id);
        body.as_object_mut().unwrap().remove("type");
        (SUBSCRIPTIONS, body)
    })]
    #[case::scalar_condition(|session_id: &str| {
        let mut body = subscription_body(CHAT, session_id);
        body["condition"] = json!(owner());
        (SUBSCRIPTIONS, body)
    })]
    #[case::webhook_transport(|session_id: &str| {
        let mut body = subscription_body(CHAT, session_id);
        body["transport"] = json!({ "method": "webhook", "callback": "https://192.0.2.1/" });
        (SUBSCRIPTIONS, body)
    })]
    #[case::unknown_session(|_: &str| (SUBSCRIPTIONS, subscription_body(CHAT, "no-such-session")))]
    #[case::chat_without_message(|_: &str| (
        "/helix/chat/messages",
        json!({ "broadcaster_id": owner(), "sender_id": owner() }),
    ))]
    #[tokio::test]
    async fn refuses_malformed_body_without_side_effects(
        #[case] request: fn(&str) -> (&'static str, Value),
    ) {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
        let (path, body) = request(&session_id);

        let (status, _) = post_json(&fake, path, &body).await;

        let ledger = fake.ledger();
        assert_eq!(
            (
                status,
                ledger.subscriptions.len(),
                ledger.unexpected_requests().count()
            ),
            (http_status::BAD_REQUEST, 0, 0)
        );
    }
}

mod unmodeled {
    use super::*;

    async fn send(fake: &FakeTwitch, method: reqwest::Method, path: &str) -> u16 {
        let url = format!("{}{path}?broadcaster_id={}", fake.api_base_url(), owner());
        support::twitch_authorized(&reqwest::Client::new(), method, url)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    #[rstest]
    #[case::channels(reqwest::Method::GET, "/helix/channels")]
    #[case::subscription_delete(reqwest::Method::DELETE, "/helix/eventsub/subscriptions")]
    #[case::chat_read(reqwest::Method::GET, "/helix/chat/messages")]
    #[case::root(reqwest::Method::GET, "/")]
    #[tokio::test]
    async fn answers_not_found_flagged_unexpected(
        #[case] method: reqwest::Method,
        #[case] path: &str,
    ) {
        let fake = start().await;

        let status = send(&fake, method.clone(), path).await;

        let ledger = fake.ledger();
        let unexpected: Vec<_> = ledger
            .unexpected_requests()
            .map(|request| (request.method.clone(), request.path.clone()))
            .collect();
        assert_eq!(
            (status, unexpected),
            (
                http_status::NOT_FOUND,
                vec![(method.as_str().to_owned(), path.to_owned())]
            )
        );
    }

    #[tokio::test]
    async fn records_query() {
        let fake = start().await;

        send(&fake, reqwest::Method::GET, "/helix/channels").await;

        assert_eq!(
            fake.ledger().requests[0].query,
            vec![("broadcaster_id".to_owned(), owner())]
        );
    }
}

mod inject {
    use super::*;

    async fn injected_chat_frame() -> (Value, String, String) {
        let fake = start().await;
        let (mut socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
        subscribe(&fake, CHAT, &session_id).await;
        let viewer = Viewer::new("200000042", "alice")
            .with_badge(ViewerBadge::Vip)
            .with_badge(ViewerBadge::Subscriber { months: 7 });

        let message_id = fake.inject_chat_message(&viewer, "!ping").await.unwrap();

        (next_frame(&mut socket).await, message_id, session_id)
    }

    #[tokio::test]
    async fn delivers_chat_notification_to_subscribed_session() {
        let (frame, _, session_id) = injected_chat_frame().await;

        assert_eq!(
            (
                frame["metadata"]["message_type"].as_str(),
                frame["metadata"]["subscription_type"].as_str(),
                frame["metadata"]["subscription_version"].as_str(),
                frame["payload"]["subscription"]["transport"]["session_id"].as_str(),
            ),
            (
                Some("notification"),
                Some(CHAT),
                Some("1"),
                Some(session_id.as_str())
            )
        );
    }

    #[tokio::test]
    async fn chat_event_carries_chatter_message() {
        let (frame, message_id, _) = injected_chat_frame().await;

        let account = TwitchAccount::default();
        let event = &frame["payload"]["event"];
        assert_eq!(
            [
                &event["message_id"],
                &event["broadcaster_user_id"],
                &event["broadcaster_user_login"],
                &event["chatter_user_id"],
                &event["chatter_user_login"],
                &event["message"]["text"],
                &event["message"]["fragments"][0]["text"],
            ],
            [
                &json!(message_id),
                &json!(account.user_id),
                &json!(account.login),
                &json!("200000042"),
                &json!("alice"),
                &json!("!ping"),
                &json!("!ping"),
            ]
        );
    }

    #[tokio::test]
    async fn chat_event_carries_badges() {
        let (frame, _, _) = injected_chat_frame().await;

        assert_eq!(
            frame["payload"]["event"]["badges"],
            json!([
                { "set_id": "vip", "id": "1", "info": "" },
                { "set_id": "subscriber", "id": "7", "info": "7" },
            ])
        );
    }

    #[tokio::test]
    async fn refuses_without_subscription() {
        let fake = start().await;
        let (_socket, _) = connect_to(fake.eventsub_ws_url()).await;

        let refusal = fake
            .inject_chat_message(&Viewer::new("200000042", "alice"), "hi")
            .await;

        assert!(
            matches!(&refusal, Err(EmulatorError::NotSubscribed { subscription_type }) if subscription_type == CHAT),
            "got {refusal:?}"
        );
    }

    #[tokio::test]
    async fn reaches_only_subscribed_session() {
        let fake = start().await;
        let (mut subscribed, subscribed_id) = connect_to(fake.eventsub_ws_url()).await;
        let (mut bystander, _) = connect_to(fake.eventsub_ws_url()).await;
        subscribe(&fake, CHAT, &subscribed_id).await;

        let reached = fake
            .inject_notification(CHAT, json!({ "message": { "text": "hi" } }))
            .await
            .unwrap();
        fake.inject_session_reconnect().await.unwrap();

        assert_eq!(
            (
                reached,
                next_frame(&mut subscribed).await["metadata"]["message_type"].clone(),
                next_frame(&mut bystander).await["metadata"]["message_type"].clone(),
            ),
            (1, json!("notification"), json!("session_reconnect")),
            "the bystander's first frame after the welcome must not be the notification"
        );
    }

    #[tokio::test]
    async fn refuses_after_session_closes() {
        let fake = start().await;
        let (mut socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
        subscribe(&fake, CHAT, &session_id).await;

        socket.close(None).await.unwrap();
        fake.wait_for("the session to close", DEADLINE, |ledger| {
            ledger.live_sessions().next().is_none().then_some(())
        })
        .await
        .unwrap();
        let refusal = fake
            .inject_chat_message(&Viewer::new("200000042", "alice"), "hi")
            .await;

        assert!(
            matches!(refusal, Err(EmulatorError::NotSubscribed { .. })),
            "got {refusal:?}"
        );
    }

    #[tokio::test]
    async fn notifies_once_per_session_holding_duplicate_type() {
        let fake = start().await;
        let (mut socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
        for condition in [
            json!({ "to_broadcaster_user_id": owner() }),
            json!({ "from_broadcaster_user_id": owner() }),
        ] {
            let mut body = subscription_body(topics::CHANNEL_RAID, &session_id);
            body["condition"] = condition;
            post_json(&fake, "/helix/eventsub/subscriptions", &body).await;
        }

        let reached = fake
            .inject_notification("channel.raid", json!({ "viewers": 5 }))
            .await
            .unwrap();
        fake.inject_session_reconnect().await.unwrap();

        assert_eq!(
            (
                reached,
                next_frame(&mut socket).await["metadata"]["message_type"].clone(),
                next_frame(&mut socket).await["metadata"]["message_type"].clone(),
            ),
            (1, json!("notification"), json!("session_reconnect"))
        );
    }
}

mod reconnect {
    use super::*;

    async fn reconnect_url(original: &mut Socket) -> String {
        let reconnect = next_frame(original).await;
        assert_eq!(reconnect["metadata"]["message_type"], "session_reconnect");
        reconnect["payload"]["session"]["reconnect_url"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn successor_inherits_subscriptions() {
        let fake = start().await;
        let (mut original, original_id) = connect_to(fake.eventsub_ws_url()).await;
        subscribe(&fake, CHAT, &original_id).await;

        fake.inject_session_reconnect().await.unwrap();
        let (mut successor, _) = connect_to(&reconnect_url(&mut original).await).await;
        fake.inject_chat_message(&Viewer::new("200000042", "alice"), "still here")
            .await
            .unwrap();

        let frame = next_frame(&mut successor).await;
        assert_eq!(frame["payload"]["event"]["message"]["text"], "still here");
    }

    #[tokio::test]
    async fn ledger_links_successor_to_original() {
        let fake = start().await;
        let (mut original, original_id) = connect_to(fake.eventsub_ws_url()).await;

        fake.inject_session_reconnect().await.unwrap();
        let (_successor, successor_id) = connect_to(&reconnect_url(&mut original).await).await;

        let ledger = fake.ledger();
        let session = ledger
            .sessions
            .iter()
            .find(|session| session.id == successor_id)
            .unwrap();
        assert_eq!(
            session.reconnected_from.as_deref(),
            Some(original_id.as_str())
        );
    }

    #[tokio::test]
    async fn closes_original_once_successor_opens() {
        let fake = start().await;
        let (mut original, _) = connect_to(fake.eventsub_ws_url()).await;

        fake.inject_session_reconnect().await.unwrap();
        let (_successor, _) = connect_to(&reconnect_url(&mut original).await).await;

        assert_eq!(
            (
                closes_within_deadline(&mut original).await,
                fake.ledger().live_sessions().count()
            ),
            (true, 1),
            "(original socket closed, live sessions)"
        );
    }

    #[tokio::test]
    async fn refuses_without_live_session() {
        let fake = start().await;

        let refusal = fake.inject_session_reconnect().await;

        assert!(
            matches!(refusal, Err(EmulatorError::NoLiveSession)),
            "got {refusal:?}"
        );
    }
}

mod users {
    use super::*;

    async fn fake_with_chatters(logins: &[&str], user_id: &str) -> FakeTwitch {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
        subscribe(&fake, CHAT, &session_id).await;
        for login in logins {
            fake.inject_chat_message(&Viewer::new(user_id, *login), "hi")
                .await
                .unwrap();
        }
        fake
    }

    #[rstest]
    #[case::no_query(String::new(), vec![owner()])]
    #[case::broadcaster_id(format!("?id={}", owner()), vec![owner()])]
    #[case::chatter_login_any_case("?login=ALICE".to_owned(), vec!["200000042".to_owned()])]
    #[case::id_with_login(
        format!("?id={}&login=alice", owner()),
        vec![owner(), "200000042".to_owned()]
    )]
    #[case::unknown_login("?login=nobody".to_owned(), vec![])]
    #[tokio::test]
    async fn lookup_resolves_known_users(#[case] query: String, #[case] expected: Vec<String>) {
        let fake = fake_with_chatters(&["alice"], "200000042").await;

        let (_, body) = get_json(&fake, &format!("/helix/users{query}")).await;

        assert_eq!(ids_of(&body), expected);
    }

    #[rstest]
    #[case::new_login_found("new_name", 1)]
    #[case::old_login_absent("old_name", 0)]
    #[tokio::test]
    async fn renamed_viewer_resolves_by_new_login(#[case] login: &str, #[case] expected: usize) {
        let fake = fake_with_chatters(&["old_name", "new_name"], "200000077").await;

        let (_, body) = get_json(&fake, &format!("/helix/users?login={login}")).await;

        assert_eq!(body["data"].as_array().unwrap().len(), expected);
    }
}

mod goals {
    use super::*;

    fn goal(id: &str, current_amount: i64) -> FakeGoal {
        FakeGoal {
            id: id.to_owned(),
            goal_type: "follower".to_owned(),
            description: String::new(),
            current_amount,
            target_amount: 100,
        }
    }

    #[rstest]
    #[case::own_broadcaster(
        format!("?broadcaster_id={}", owner()),
        reqwest::StatusCode::OK,
        vec!["goal-a", "goal-b"]
    )]
    #[case::foreign_broadcaster(
        "?broadcaster_id=999".to_owned(),
        reqwest::StatusCode::UNAUTHORIZED,
        vec![]
    )]
    #[case::no_broadcaster(String::new(), reqwest::StatusCode::BAD_REQUEST, vec![])]
    #[tokio::test]
    async fn served_only_to_own_broadcaster(
        #[case] query: String,
        #[case] expected_status: reqwest::StatusCode,
        #[case] expected_ids: Vec<&str>,
    ) {
        let fake = FakeTwitch::start(FakeTwitchConfig {
            goals: vec![goal("goal-a", 3), goal("goal-b", 9)],
            ..config()
        })
        .await
        .unwrap();

        let (status, body) = get_json(&fake, &format!("/helix/goals{query}")).await;

        assert_eq!(
            (
                status,
                ids_of(&body),
                fake.ledger().unexpected_requests().count()
            ),
            (
                expected_status,
                expected_ids.into_iter().map(str::to_owned).collect(),
                0
            )
        );
    }
}

mod shield_mode {
    use super::*;

    #[tokio::test]
    async fn reads_inactive_for_broadcaster() {
        let fake = start().await;

        let (status, body) = get_json(
            &fake,
            &format!(
                "/helix/moderation/shield_mode?broadcaster_id={}&moderator_id={}",
                owner(),
                owner()
            ),
        )
        .await;

        assert_eq!(
            (status, body),
            (
                reqwest::StatusCode::OK,
                json!({ "data": [{
                    "is_active": false,
                    "moderator_id": "",
                    "moderator_name": "",
                    "moderator_login": "",
                    "last_activated_at": "",
                }] })
            )
        );
    }

    #[rstest]
    #[case::no_broadcaster(format!("?moderator_id={}", owner()), reqwest::StatusCode::BAD_REQUEST)]
    #[case::foreign_moderator(
        format!("?broadcaster_id={}&moderator_id=999", owner()),
        reqwest::StatusCode::UNAUTHORIZED
    )]
    #[case::no_moderator(format!("?broadcaster_id={}", owner()), reqwest::StatusCode::UNAUTHORIZED)]
    #[case::foreign_broadcaster(
        format!("?broadcaster_id=999&moderator_id={}", owner()),
        reqwest::StatusCode::FORBIDDEN
    )]
    #[tokio::test]
    async fn refuses_status_request(
        #[case] query: String,
        #[case] expected_status: reqwest::StatusCode,
    ) {
        let fake = start().await;

        let (status, _) = get_json(&fake, &format!("/helix/moderation/shield_mode{query}")).await;

        assert_eq!(
            (status, fake.ledger().unexpected_requests().count()),
            (expected_status, 0)
        );
    }
}

mod tap {
    use super::*;

    const CHAT_PATH: &str = "/helix/chat/messages";

    fn chat_body() -> Value {
        json!({ "broadcaster_id": "1", "sender_id": "1", "message": "hello" })
    }

    #[tokio::test]
    async fn streams_requests_to_tap() {
        let fake = start().await;
        let mut tap = fake.tap_requests();

        let (status, _) = post_json(&fake, CHAT_PATH, &chat_body()).await;
        let tapped = timeout(DEADLINE, tap.recv()).await.unwrap().unwrap();

        assert_eq!(
            (status, tapped.request.body),
            (http_status::OK, Some(chat_body()))
        );
    }

    #[tokio::test]
    async fn keeps_only_sentinel_in_ledger() {
        let fake = start().await;
        let mut tap = fake.tap_requests();

        post_json(&fake, CHAT_PATH, &chat_body()).await;
        timeout(DEADLINE, tap.recv()).await.unwrap().unwrap();

        let ledger = fake.ledger();
        let kept: Vec<&str> = ledger
            .requests
            .iter()
            .map(|request| request.path.as_str())
            .collect();
        assert_eq!(
            (kept, ledger.unexpected_requests().count()),
            (vec![TAP_SENTINEL_PATH], 1)
        );
    }
}

mod shutdown {
    use super::*;

    #[tokio::test]
    async fn closes_open_sockets() {
        let fake = start().await;
        let (mut socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
        subscribe(&fake, CHAT, &session_id).await;

        timeout(DEADLINE, fake.shutdown())
            .await
            .expect("shutdown finishes within its grace period");

        assert!(
            closes_within_deadline(&mut socket).await,
            "open socket survived shutdown"
        );
    }

    #[tokio::test]
    async fn releases_serving_tasks() {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
        subscribe(&fake, CHAT, &session_id).await;
        let mut state_held_by_serving_tasks = fake.tap_requests();

        timeout(DEADLINE, fake.shutdown())
            .await
            .expect("shutdown finishes within its grace period");

        let released = timeout(DEADLINE, state_held_by_serving_tasks.recv()).await;
        assert!(
            matches!(released, Ok(None)),
            "a serving task outlived shutdown"
        );
    }
}

mod whisper {
    use super::*;

    #[tokio::test]
    async fn accepts_broadcaster_whisper_with_no_content() {
        let fake = start().await;

        let status = post_whisper(
            &fake,
            &config().broadcaster_user_id,
            "200000042",
            &json!({ "message": "psst" }),
        )
        .await;

        assert_eq!(
            (status, fake.ledger().unexpected_requests().count()),
            (http_status::NO_CONTENT, 0)
        );
    }

    #[rstest]
    #[case::foreign_sender(
        "200000999".to_owned(),
        "200000042",
        json!({ "message": "psst" }),
        http_status::UNAUTHORIZED
    )]
    #[case::no_recipient(
        config().broadcaster_user_id,
        "",
        json!({ "message": "psst" }),
        http_status::BAD_REQUEST
    )]
    #[case::empty_message(
        config().broadcaster_user_id,
        "200000042",
        json!({ "message": "" }),
        http_status::BAD_REQUEST
    )]
    #[case::no_message(
        config().broadcaster_user_id,
        "200000042",
        json!({}),
        http_status::BAD_REQUEST
    )]
    #[tokio::test]
    async fn refuses_invalid_whisper(
        #[case] from: String,
        #[case] to: &str,
        #[case] body: Value,
        #[case] expected: u16,
    ) {
        let fake = start().await;

        let status = post_whisper(&fake, &from, to, &body).await;

        assert_eq!(status, expected);
    }
}

mod followers {
    use super::*;

    fn follow(user_id: &str, login: &str, followed_at: &str) -> Value {
        json!({
            "user_id": user_id,
            "user_login": login,
            "user_name": login,
            "broadcaster_user_id": owner(),
            "broadcaster_user_login": "streamer",
            "broadcaster_user_name": "streamer",
            "followed_at": followed_at,
        })
    }

    #[rstest]
    #[case::refollowed_user(
        format!("?broadcaster_id={}&user_id=200000042&first=1", owner()),
        reqwest::StatusCode::OK,
        vec![("200000042", "2025-06-07T08:09:10Z")]
    )]
    #[case::unknown_user(
        format!("?broadcaster_id={}&user_id=200000099&first=1", owner()),
        reqwest::StatusCode::OK,
        vec![]
    )]
    #[case::every_follower_newest_first(
        format!("?broadcaster_id={}", owner()),
        reqwest::StatusCode::OK,
        vec![
            ("200000042", "2025-06-07T08:09:10Z"),
            ("200000043", "2024-02-03T04:05:06Z"),
        ]
    )]
    #[case::first_page(
        format!("?broadcaster_id={}&first=1", owner()),
        reqwest::StatusCode::OK,
        vec![("200000042", "2025-06-07T08:09:10Z")]
    )]
    #[case::foreign_broadcaster(
        "?broadcaster_id=999&user_id=200000042".to_owned(),
        reqwest::StatusCode::OK,
        vec![]
    )]
    #[case::no_broadcaster(
        "?user_id=200000042".to_owned(),
        reqwest::StatusCode::BAD_REQUEST,
        vec![]
    )]
    #[tokio::test]
    async fn answer_from_injected_follows(
        #[case] query: String,
        #[case] expected_status: reqwest::StatusCode,
        #[case] expected_rows: Vec<(&str, &str)>,
    ) {
        let fake = start().await;
        let (_socket, session_id) = connect_to(fake.eventsub_ws_url()).await;
        subscribe(&fake, topics::CHANNEL_FOLLOW, &session_id).await;
        for event in [
            follow("200000042", "alice", "2024-01-02T03:04:05Z"),
            follow("200000043", "bob", "2024-02-03T04:05:06Z"),
            follow("200000042", "alice", "2025-06-07T08:09:10Z"),
        ] {
            fake.inject_notification(topics::CHANNEL_FOLLOW, event)
                .await
                .unwrap();
        }

        let (status, body) = get_json(&fake, &format!("/helix/channels/followers{query}")).await;

        let rows: Vec<(&str, &str)> = body["data"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .map(|row| {
                        (
                            row["user_id"].as_str().unwrap(),
                            row["followed_at"].as_str().unwrap(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(
            (status, rows, fake.ledger().unexpected_requests().count()),
            (expected_status, expected_rows, 0)
        );
    }
}

mod banned_users {
    use super::*;

    #[rstest]
    #[case::permanent(None, "")]
    #[case::timeout(Some("2026-10-06T10:10:00Z"), "2026-10-06T10:10:00Z")]
    #[tokio::test]
    async fn maps_injected_ban_to_helix_row(
        #[case] ends_at: Option<&str>,
        #[case] expected_expiry: &str,
    ) {
        let (fake, _socket) =
            fake_with_bans(&[(topics::CHANNEL_BAN, ban_event(VIEWER, "alice", ends_at))]).await;

        let (status, body) = get_banned(&fake, &format!("?broadcaster_id={}", owner())).await;

        assert_eq!(
            (status, &body["data"][0]),
            (
                reqwest::StatusCode::OK,
                &json!({
                    "user_id": VIEWER,
                    "user_login": "alice",
                    "user_name": "ALICE",
                    "expires_at": expected_expiry,
                    "created_at": "2026-10-06T10:00:00Z",
                    "reason": "spam",
                    "moderator_id": "300000001",
                    "moderator_login": "modbot",
                    "moderator_name": "ModBot",
                })
            )
        );
    }

    #[tokio::test]
    async fn pages_newest_first_through_cursor() {
        let events: Vec<(&str, Value)> = ["200000001", "200000002", "200000003"]
            .into_iter()
            .map(|id| (topics::CHANNEL_BAN, ban_event(id, "viewer", None)))
            .collect();
        let (fake, _socket) = fake_with_bans(&events).await;
        let owner = owner();

        let (_, first_page) = get_banned(&fake, &format!("?broadcaster_id={owner}&first=2")).await;
        let cursor = first_page["pagination"]["cursor"].as_str().unwrap();
        let (_, last_page) = get_banned(
            &fake,
            &format!("?broadcaster_id={owner}&first=2&after={cursor}"),
        )
        .await;

        assert_eq!(
            (
                banned_ids(&first_page),
                banned_ids(&last_page),
                last_page["pagination"].clone(),
            ),
            (vec!["200000003", "200000002"], vec!["200000001"], json!({}),)
        );
    }

    #[rstest]
    #[case::default_size("", reqwest::StatusCode::OK, 20)]
    #[case::smallest("&first=1", reqwest::StatusCode::OK, 1)]
    #[case::largest("&first=100", reqwest::StatusCode::OK, 100)]
    #[case::over_cap("&first=101", reqwest::StatusCode::BAD_REQUEST, 0)]
    #[case::zero("&first=0", reqwest::StatusCode::BAD_REQUEST, 0)]
    #[case::not_number("&first=many", reqwest::StatusCode::BAD_REQUEST, 0)]
    #[tokio::test]
    async fn page_size_follows_helix_limits(
        #[case] extra: &str,
        #[case] expected_status: reqwest::StatusCode,
        #[case] expected_rows: usize,
    ) {
        let events: Vec<(&str, Value)> = (0..101)
            .map(|n| {
                (
                    topics::CHANNEL_BAN,
                    ban_event(&format!("2000{n:05}"), "viewer", None),
                )
            })
            .collect();
        let (fake, _socket) = fake_with_bans(&events).await;

        let (status, body) =
            get_banned(&fake, &format!("?broadcaster_id={}{extra}", owner())).await;

        let rows = body["data"].as_array().map_or(0, Vec::len);
        assert_eq!((status, rows), (expected_status, expected_rows));
    }

    #[rstest]
    #[case::no_broadcaster(String::new(), reqwest::StatusCode::BAD_REQUEST)]
    #[case::blank_broadcaster("?broadcaster_id=".to_owned(), reqwest::StatusCode::BAD_REQUEST)]
    #[case::foreign_broadcaster("?broadcaster_id=999".to_owned(), reqwest::StatusCode::UNAUTHORIZED)]
    #[case::blank_cursor(
        format!("?broadcaster_id={}&after=", owner()),
        reqwest::StatusCode::BAD_REQUEST
    )]
    #[case::garbage_cursor(
        format!("?broadcaster_id={}&after=garbage", owner()),
        reqwest::StatusCode::BAD_REQUEST
    )]
    #[tokio::test]
    async fn refuses_invalid_listing(
        #[case] query: String,
        #[case] expected_status: reqwest::StatusCode,
    ) {
        let (fake, _socket) =
            fake_with_bans(&[(topics::CHANNEL_BAN, ban_event(VIEWER, "alice", None))]).await;

        let (status, _) = get_banned(&fake, &query).await;

        assert_eq!(
            (status, fake.ledger().unexpected_requests().count()),
            (expected_status, 0)
        );
    }

    #[tokio::test]
    async fn injected_unban_drops_row() {
        let (fake, _socket) = fake_with_bans(&[
            (topics::CHANNEL_BAN, ban_event(VIEWER, "alice", None)),
            (topics::CHANNEL_BAN, ban_event("200000043", "bob", None)),
            (topics::CHANNEL_UNBAN, ban_event("200000043", "bob", None)),
        ])
        .await;

        let (_, body) = get_banned(&fake, &format!("?broadcaster_id={}", owner())).await;

        assert_eq!(banned_ids(&body), vec![VIEWER]);
    }

    #[tokio::test]
    async fn injected_reban_replaces_row() {
        let (fake, _socket) = fake_with_bans(&[
            (topics::CHANNEL_BAN, ban_event(VIEWER, "alice", None)),
            (
                topics::CHANNEL_BAN,
                ban_event(VIEWER, "alice", Some("2026-10-06T11:00:00Z")),
            ),
        ])
        .await;

        let (_, body) = get_banned(&fake, &format!("?broadcaster_id={}", owner())).await;

        assert_eq!(
            (banned_ids(&body), body["data"][0]["expires_at"].clone()),
            (vec![VIEWER], json!("2026-10-06T11:00:00Z"))
        );
    }
}

mod unban {
    use super::*;

    fn unban_viewer_query() -> String {
        format!(
            "?broadcaster_id={}&moderator_id={}&user_id={VIEWER}",
            owner(),
            owner()
        )
    }

    async fn banned_viewer() -> (FakeTwitch, Socket) {
        fake_with_bans(&[(topics::CHANNEL_BAN, ban_event(VIEWER, "alice", None))]).await
    }

    #[tokio::test]
    async fn answers_no_content() {
        let (fake, _socket) = banned_viewer().await;

        let (status, _) = delete_ban(&fake, &unban_viewer_query()).await;

        assert_eq!(status, reqwest::StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn lifts_ban() {
        let (fake, _socket) = banned_viewer().await;

        delete_ban(&fake, &unban_viewer_query()).await;

        let (_, list) = get_banned(&fake, &format!("?broadcaster_id={}", owner())).await;
        assert_eq!(banned_ids(&list), Vec::<&str>::new());
    }

    #[tokio::test]
    async fn notifies_channel_unban() {
        let (fake, mut socket) = banned_viewer().await;
        let _ban_notification = next_frame(&mut socket).await;

        delete_ban(&fake, &unban_viewer_query()).await;
        let frame = next_frame(&mut socket).await;

        assert_eq!(
            (
                frame["payload"]["subscription"]["type"].clone(),
                frame["payload"]["event"]["user_id"].clone(),
            ),
            (json!("channel.unban"), json!(VIEWER))
        );
    }

    #[tokio::test]
    async fn answers_bad_request_naming_user_not_banned() {
        let (fake, _socket) = banned_viewer().await;
        let query = format!(
            "?broadcaster_id={}&moderator_id={}&user_id=200000099",
            owner(),
            owner()
        );

        let (status, body) = delete_ban(&fake, &query).await;

        assert_eq!(
            (status, body.to_lowercase().contains("not banned")),
            (reqwest::StatusCode::BAD_REQUEST, true),
            "{body}"
        );
    }

    #[rstest]
    #[case::no_user(
        format!("?broadcaster_id={}&moderator_id={}", owner(), owner()),
        reqwest::StatusCode::BAD_REQUEST
    )]
    #[case::no_moderator(
        format!("?broadcaster_id={}&user_id={VIEWER}", owner()),
        reqwest::StatusCode::BAD_REQUEST
    )]
    #[case::no_broadcaster(
        format!("?moderator_id={}&user_id={VIEWER}", owner()),
        reqwest::StatusCode::BAD_REQUEST
    )]
    #[case::foreign_broadcaster(
        format!("?broadcaster_id=999&moderator_id={}&user_id={VIEWER}", owner()),
        reqwest::StatusCode::UNAUTHORIZED
    )]
    #[case::foreign_moderator(
        format!("?broadcaster_id={}&moderator_id=999&user_id={VIEWER}", owner()),
        reqwest::StatusCode::UNAUTHORIZED
    )]
    #[tokio::test]
    async fn refuses_invalid_request_keeping_ban(
        #[case] query: String,
        #[case] expected_status: reqwest::StatusCode,
    ) {
        let (fake, _socket) = banned_viewer().await;

        let (status, body) = delete_ban(&fake, &query).await;

        let (_, list) = get_banned(&fake, &format!("?broadcaster_id={}", owner())).await;
        assert_eq!(
            (
                status,
                body.to_lowercase().contains("not banned"),
                banned_ids(&list)
            ),
            (expected_status, false, vec![VIEWER])
        );
    }
}
