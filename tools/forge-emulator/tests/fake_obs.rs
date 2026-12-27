use forge_events::test_support::CapturingPublisher;
use forge_obs::vocabulary::event_kinds as obs_kinds;
use std::sync::Arc;
use std::time::Duration;

use crate::support;

use forge_emulator::EmulatorError;
use forge_emulator::fakes::obs::{
    Authentication, FakeInput, FakeObs, FakeObsConfig, ObsLedger, STATUS_OUTPUT_NOT_RUNNING,
    STATUS_STUDIO_MODE_NOT_ACTIVE, STATUS_UNKNOWN_REQUEST_TYPE, authentication_string,
};
use forge_obs::{ObsClient, ObsError, ObsSink, probe_connection};
use futures_util::{SinkExt, StreamExt};
use rstest::rstest;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const PASSWORD: &str = "obs-fake-secret-7c1d";
const WAIT: Duration = Duration::from_secs(30);

fn with_password() -> FakeObsConfig {
    FakeObsConfig {
        password: Some(PASSWORD.to_owned()),
        ..FakeObsConfig::default()
    }
}

async fn open(fake: &FakeObs) -> (Socket, Value) {
    let (mut socket, _) = tokio_tungstenite::connect_async(fake.url()).await.unwrap();
    let hello = next_json(&mut socket).await.expect("a Hello frame");
    (socket, hello)
}

async fn next_json(socket: &mut Socket) -> Option<Value> {
    loop {
        match timeout(WAIT, socket.next()).await.ok()?? {
            Ok(Message::Text(text)) => return serde_json::from_str(text.as_str()).ok(),
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

async fn close_code(socket: &mut Socket) -> Option<u16> {
    loop {
        match timeout(WAIT, socket.next()).await.ok()?? {
            Ok(Message::Close(frame)) => return frame.map(|frame| u16::from(frame.code)),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

async fn send(socket: &mut Socket, value: Value) {
    socket
        .send(Message::Text(value.to_string().into()))
        .await
        .unwrap();
}

fn answer_to(hello: &Value, password: &str) -> Value {
    let auth = &hello["d"]["authentication"];
    json!(authentication_string(
        password,
        auth["salt"].as_str().unwrap(),
        auth["challenge"].as_str().unwrap()
    ))
}

async fn identified(fake: &FakeObs, subscriptions: Option<u64>) -> Socket {
    let (mut socket, hello) = open(fake).await;
    let mut data = json!({ "rpcVersion": 1, "authentication": answer_to(&hello, PASSWORD) });
    if let Some(subscriptions) = subscriptions {
        data["eventSubscriptions"] = json!(subscriptions);
    }
    send(&mut socket, json!({ "op": 1, "d": data })).await;
    let reply = next_json(&mut socket).await.unwrap();
    assert_eq!(reply["op"], 2, "{reply}");
    socket
}

async fn request(socket: &mut Socket, request_type: &str, data: Value) -> Value {
    send(
        socket,
        json!({ "op": 6, "d": { "requestType": request_type, "requestId": "r1", "requestData": data } }),
    )
    .await;
    loop {
        let frame = next_json(socket).await.unwrap();
        if frame["op"] == 7 {
            return frame["d"].clone();
        }
    }
}

async fn wait_ledger<T>(
    fake: &FakeObs,
    probe: impl FnMut(&ObsLedger) -> Option<T>,
) -> Result<T, EmulatorError> {
    fake.wait_for("ledger state", WAIT, probe).await
}

fn pushed_types(fake: &FakeObs) -> Vec<String> {
    fake.ledger()
        .events
        .into_iter()
        .map(|event| event.event_type)
        .collect()
}

fn status_code(response: &Value) -> Value {
    response["requestStatus"]["code"].clone()
}

async fn probe_with(fake: &FakeObs, password: &str) -> Result<usize, ObsError> {
    probe_connection(&forge_obs::ObsEndpoint::new(
        support::LOOPBACK,
        fake.port(),
        password,
    ))
    .await
    .map(|probe| probe.scene_count)
}

async fn connected_client(fake: &FakeObs) -> (ObsClient, Arc<CapturingPublisher>) {
    let captured = Arc::new(CapturingPublisher::default());
    let client = ObsClient::connect(
        forge_obs::ObsConnectConfig {
            endpoint: forge_obs::ObsEndpoint::parse(&fake.url(), PASSWORD).unwrap(),
            timing: forge_obs::ObsTiming::default(),
        },
        captured.clone(),
    )
    .await
    .unwrap();
    (client, captured)
}

async fn set_studio_mode(socket: &mut Socket, enabled: bool) -> Value {
    request(
        socket,
        "SetStudioModeEnabled",
        json!({ "studioModeEnabled": enabled }),
    )
    .await
}

async fn studio_session() -> (FakeObs, Socket) {
    let fake = FakeObs::start(with_password()).await.unwrap();
    let mut socket = identified(&fake, None).await;
    set_studio_mode(&mut socket, true).await;
    (fake, socket)
}

async fn set_preview(socket: &mut Socket, data: Value) -> Value {
    request(socket, "SetCurrentPreviewScene", data).await
}

fn text(frame: Value) -> Message {
    Message::Text(frame.to_string().into())
}

fn offline_config() -> FakeObsConfig {
    FakeObsConfig {
        online_at_boot: false,
        ..FakeObsConfig::default()
    }
}

fn input(name: &str) -> FakeInput {
    FakeInput {
        name: name.to_owned(),
        kind: "pulse_input_capture".to_owned(),
        muted: false,
    }
}

mod forge_probe {
    use super::*;

    #[tokio::test]
    async fn reads_scene_count() {
        let fake = FakeObs::start(with_password()).await.unwrap();

        let scene_count = probe_with(&fake, PASSWORD).await.unwrap();

        assert_eq!(scene_count, 2);
    }

    #[tokio::test]
    async fn authenticates_session() {
        let fake = FakeObs::start(with_password()).await.unwrap();

        probe_with(&fake, PASSWORD).await.unwrap();

        assert_eq!(
            fake.ledger().sessions[0].authentication,
            Authentication::Accepted
        );
    }

    #[tokio::test]
    async fn maps_wrong_password_to_authentication_failure() {
        let fake = FakeObs::start(with_password()).await.unwrap();

        let outcome = probe_with(&fake, "not-the-password").await;

        assert!(
            matches!(outcome, Err(ObsError::Authentication)),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn wrong_password_closes_session_with_4009() {
        let fake = FakeObs::start(with_password()).await.unwrap();

        let _refused = probe_with(&fake, "not-the-password").await;

        let session = wait_ledger(&fake, |ledger| {
            ledger.sessions.first().filter(|s| s.closed).cloned()
        })
        .await
        .unwrap();
        assert_eq!(
            (session.authentication, session.close_code),
            (Authentication::Rejected, Some(4009))
        );
    }
}

mod forge_client {
    use super::*;

    #[tokio::test]
    async fn priming_requests_are_all_modeled() {
        let fake = FakeObs::start(with_password()).await.unwrap();

        let (_client, _captured) = connected_client(&fake).await;

        wait_ledger(&fake, |ledger| {
            ledger
                .requests
                .iter()
                .any(|r| r.request_type == "GetRecordStatus")
                .then_some(())
        })
        .await
        .unwrap();
        let unanswered: Vec<_> = fake
            .ledger()
            .requests
            .into_iter()
            .filter(|r| r.code == STATUS_UNKNOWN_REQUEST_TYPE)
            .collect();
        assert!(unanswered.is_empty(), "{unanswered:?}");
    }

    #[tokio::test]
    async fn publishes_connected() {
        let fake = FakeObs::start(with_password()).await.unwrap();

        let (_client, captured) = connected_client(&fake).await;

        let connected = timeout(
            WAIT,
            captured.wait_for_kind(obs_kinds::CONNECTION_CONNECTED),
        )
        .await;
        assert!(
            connected.is_ok(),
            "forge's client never reported the connection"
        );
    }

    mod scene_switch {
        use super::*;

        async fn switched_to_brb() -> (FakeObs, ObsClient, Arc<CapturingPublisher>) {
            let fake = FakeObs::start(with_password()).await.unwrap();
            let (client, captured) = connected_client(&fake).await;
            wait_ledger(&fake, |ledger| ledger.live_sessions().next().map(|_| ()))
                .await
                .unwrap();
            timeout(
                WAIT,
                captured.wait_for_kind(obs_kinds::CONNECTION_CONNECTED),
            )
            .await
            .expect("forge's client reported the connection");
            client.set_scene("BRB").await.unwrap();
            (fake, client, captured)
        }

        #[tokio::test]
        async fn sets_program_scene() {
            let (fake, _client, _captured) = switched_to_brb().await;

            assert_eq!(fake.current_scene().as_deref(), Some("BRB"));
        }

        #[tokio::test]
        async fn echoes_scene_changed_event() {
            let (_fake, _client, captured) = switched_to_brb().await;

            let echoed = timeout(WAIT, captured.wait_for_kind(obs_kinds::SCENE_CHANGED)).await;

            assert!(echoed.is_ok(), "forge's client never saw the scene change");
        }
    }
}

mod protocol {
    use super::*;

    #[rstest]
    #[case::request_before_identify(
        false,
        text(json!({ "op": 6, "d": { "requestType": "GetVersion", "requestId": "1" } })),
        4007
    )]
    #[case::unsupported_rpc_version(false, text(json!({ "op": 1, "d": { "rpcVersion": 2 } })), 4010)]
    #[case::identify_without_authentication(
        false,
        text(json!({ "op": 1, "d": { "rpcVersion": 1 } })),
        4009
    )]
    #[case::frame_without_op(false, text(json!({ "d": { "rpcVersion": 1 } })), 4003)]
    #[case::not_json(false, Message::Text("{not json".into()), 4002)]
    #[case::second_identify(true, text(json!({ "op": 1, "d": { "rpcVersion": 1 } })), 4008)]
    #[case::unknown_op_code(true, text(json!({ "op": 42, "d": {} })), 4006)]
    #[tokio::test]
    async fn closes_with_spec_code(
        #[case] identify_first: bool,
        #[case] frame: Message,
        #[case] expected: u16,
    ) {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut socket = if identify_first {
            identified(&fake, None).await
        } else {
            open(&fake).await.0
        };

        socket.send(frame).await.unwrap();

        assert_eq!(close_code(&mut socket).await, Some(expected));
    }
}

mod hello {
    use super::*;

    #[rstest]
    #[case::with_password(with_password(), true)]
    #[case::without_password(FakeObsConfig::default(), false)]
    #[tokio::test]
    async fn carries_auth_challenge(#[case] config: FakeObsConfig, #[case] expected: bool) {
        let fake = FakeObs::start(config).await.unwrap();

        let (_, hello) = open(&fake).await;

        assert_eq!(
            hello["d"]["authentication"]["challenge"].is_string(),
            expected
        );
    }

    #[tokio::test]
    async fn announces_rpc_version() {
        let fake = FakeObs::start(with_password()).await.unwrap();

        let (_, hello) = open(&fake).await;

        assert_eq!(hello["d"]["rpcVersion"], 1);
    }
}

mod requests {
    use super::*;

    #[rstest]
    #[case::unknown_program_scene("SetCurrentProgramScene", json!({ "sceneName": "Nope" }), 600)]
    #[case::program_scene_without_name("SetCurrentProgramScene", json!({}), 300)]
    #[case::mute_without_flag("SetInputMute", json!({ "inputName": "Mic/Aux" }), 300)]
    #[case::volume_of_unknown_input("GetInputVolume", json!({ "inputName": "Nope" }), 600)]
    #[case::unknown_scene_item(
        "GetSceneItemEnabled",
        json!({ "sceneName": "Main", "sceneItemId": 99 }),
        600
    )]
    #[case::get_preview_outside_studio_mode(
        "GetCurrentPreviewScene",
        json!({}),
        STATUS_STUDIO_MODE_NOT_ACTIVE
    )]
    #[case::set_preview_outside_studio_mode(
        "SetCurrentPreviewScene",
        json!({ "sceneName": "BRB" }),
        STATUS_STUDIO_MODE_NOT_ACTIVE
    )]
    #[case::stop_idle_stream("StopStream", json!({}), STATUS_OUTPUT_NOT_RUNNING)]
    #[case::unadvertised_type("TriggerHotkeyByName", json!({}), STATUS_UNKNOWN_REQUEST_TYPE)]
    #[tokio::test]
    async fn fail_with_spec_status(
        #[case] request_type: &str,
        #[case] data: Value,
        #[case] expected: u16,
    ) {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut socket = identified(&fake, None).await;

        let response = request(&mut socket, request_type, data).await;

        assert_eq!(
            (
                response["requestStatus"]["result"].clone(),
                status_code(&response)
            ),
            (json!(false), json!(expected))
        );
    }
}

mod stream {
    use super::*;

    #[tokio::test]
    async fn refuses_start_while_running() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut socket = identified(&fake, None).await;
        let first = request(&mut socket, "StartStream", json!({})).await;

        let second = request(&mut socket, "StartStream", json!({})).await;

        assert_eq!(
            (status_code(&first), status_code(&second)),
            (json!(100), json!(500))
        );
    }

    #[tokio::test]
    async fn start_pushes_starting_then_started() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut socket = identified(&fake, None).await;

        fake.set_streaming(true).unwrap();

        let mut states = Vec::new();
        for _ in 0..2 {
            let frame = next_json(&mut socket).await.unwrap();
            states.push(frame["d"]["eventData"]["outputState"].clone());
        }
        assert_eq!(
            states,
            [
                json!("OBS_WEBSOCKET_OUTPUT_STARTING"),
                json!("OBS_WEBSOCKET_OUTPUT_STARTED")
            ]
        );
    }
}

mod events {
    use super::*;

    #[tokio::test]
    async fn reach_only_subscribed_category() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        const OUTPUTS: u64 = 1 << 6;
        let mut outputs_only = identified(&fake, Some(OUTPUTS)).await;

        fake.switch_scene("BRB").unwrap();
        fake.set_streaming(true).unwrap();

        let first = next_json(&mut outputs_only).await.unwrap();
        assert_eq!(
            (
                first["d"]["eventType"].clone(),
                first["d"]["eventIntent"].clone()
            ),
            (json!("StreamStateChanged"), json!(OUTPUTS))
        );
    }
}

mod input_mute {
    use super::*;

    #[tokio::test]
    async fn pushes_new_state() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let _socket = identified(&fake, None).await;

        let pushed = fake.set_input_mute("Mic/Aux", true).unwrap();

        assert_eq!((pushed, fake.input_muted("Mic/Aux")), (1, Some(true)));
    }

    #[tokio::test]
    async fn repeat_pushes_nothing() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let _socket = identified(&fake, None).await;
        fake.set_input_mute("Mic/Aux", true).unwrap();

        let repeated = fake.set_input_mute("Mic/Aux", true).unwrap();

        assert_eq!(repeated, 0);
    }
}

mod studio {
    use super::*;

    #[rstest]
    #[case::scene(|fake: &FakeObs| fake.switch_scene("Nope"))]
    #[case::input(|fake: &FakeObs| fake.set_input_mute("Nope", true))]
    #[tokio::test]
    async fn refuses_unknown(#[case] change: fn(&FakeObs) -> Result<usize, EmulatorError>) {
        let fake = FakeObs::start(FakeObsConfig::default()).await.unwrap();

        let refused = change(&fake);

        assert!(
            matches!(refused, Err(EmulatorError::FakeObsRefused { .. })),
            "{refused:?}"
        );
    }
}

mod restart {
    use super::*;

    #[tokio::test]
    async fn closes_sessions_going_away() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut before = identified(&fake, None).await;

        let closed = fake.restart(Duration::from_millis(30)).await.unwrap();

        assert_eq!((closed, close_code(&mut before).await), (1, Some(1001)));
    }

    #[tokio::test]
    async fn accepts_on_same_port() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let _before = identified(&fake, None).await;
        fake.restart(Duration::from_millis(30)).await.unwrap();

        let _after = identified(&fake, None).await;

        assert_eq!(fake.ledger().live_sessions().count(), 1);
    }
}

mod lifecycle {
    use super::*;

    #[tokio::test]
    async fn refuses_connections_until_online() {
        let fake = FakeObs::start(offline_config()).await.unwrap();

        let refused = tokio_tungstenite::connect_async(fake.url()).await;
        fake.go_online().await.unwrap();
        let accepted = tokio_tungstenite::connect_async(fake.url()).await;

        assert!(
            refused.is_err() && accepted.is_ok(),
            "{:?}",
            refused.map(|_| ())
        );
    }

    #[tokio::test]
    async fn refuses_go_online_while_online() {
        let online = FakeObs::start(FakeObsConfig::default()).await.unwrap();

        let started_twice = online.go_online().await;

        assert!(
            matches!(started_twice, Err(EmulatorError::FakeObsRefused { .. })),
            "{started_twice:?}"
        );
    }

    #[tokio::test]
    async fn refuses_restart_while_offline() {
        let offline = FakeObs::start(offline_config()).await.unwrap();

        let restarted = offline.restart(Duration::from_millis(1)).await;

        assert!(
            matches!(restarted, Err(EmulatorError::FakeObsRefused { .. })),
            "{restarted:?}"
        );
    }
}

mod config {
    use super::*;

    #[rstest]
    #[case::no_scenes(FakeObsConfig {
        scenes: Vec::new(),
        ..FakeObsConfig::default()
    })]
    #[case::repeated_scene(FakeObsConfig {
        scenes: vec!["Main".to_owned(), "Main".to_owned()],
        ..FakeObsConfig::default()
    })]
    #[case::current_scene_not_listed(FakeObsConfig {
        current_scene: Some("Elsewhere".to_owned()),
        ..FakeObsConfig::default()
    })]
    #[case::repeated_input(FakeObsConfig {
        inputs: vec![input("Mic"), input("Mic")],
        ..FakeObsConfig::default()
    })]
    #[case::empty_password(FakeObsConfig {
        password: Some(String::new()),
        ..FakeObsConfig::default()
    })]
    #[tokio::test]
    async fn refuses_before_listening(#[case] config: FakeObsConfig) {
        let outcome = FakeObs::start(config).await;

        assert!(matches!(
            outcome,
            Err(EmulatorError::InvalidFakeConfig { .. })
        ));
    }
}

mod scenes {
    use super::*;

    #[tokio::test]
    async fn starts_on_configured_scene() {
        let fake = FakeObs::start(FakeObsConfig {
            current_scene: Some("BRB".to_owned()),
            ..with_password()
        })
        .await
        .unwrap();
        let mut socket = identified(&fake, None).await;

        let response = request(&mut socket, "GetCurrentProgramScene", json!({})).await;

        assert_eq!(response["responseData"]["sceneName"], "BRB");
    }
}

mod studio_mode {
    use super::*;

    #[tokio::test]
    async fn starts_disabled() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut socket = identified(&fake, None).await;

        let enabled = request(&mut socket, "GetStudioModeEnabled", json!({})).await;

        assert_eq!(enabled["responseData"]["studioModeEnabled"], false);
    }

    #[tokio::test]
    async fn enable_pushes_state_change() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut socket = identified(&fake, None).await;

        let first = set_studio_mode(&mut socket, true).await;

        let events = fake.ledger().events;
        assert_eq!(
            (
                status_code(&first),
                events
                    .iter()
                    .map(|event| (event.event_type.clone(), event.data.clone()))
                    .collect::<Vec<_>>()
            ),
            (
                json!(100),
                vec![(
                    "StudioModeStateChanged".to_owned(),
                    json!({ "studioModeEnabled": true })
                )]
            )
        );
    }

    #[tokio::test]
    async fn enable_reports_enabled() {
        let (_fake, mut socket) = studio_session().await;

        let enabled = request(&mut socket, "GetStudioModeEnabled", json!({})).await;

        assert_eq!(enabled["responseData"]["studioModeEnabled"], true);
    }

    #[tokio::test]
    async fn repeat_enable_pushes_nothing() {
        let (fake, mut socket) = studio_session().await;

        set_studio_mode(&mut socket, true).await;

        assert_eq!(pushed_types(&fake), ["StudioModeStateChanged"]);
    }

    #[tokio::test]
    async fn disable_refuses_preview_requests() {
        let (_fake, mut socket) = studio_session().await;
        set_studio_mode(&mut socket, false).await;

        let set = set_preview(&mut socket, json!({ "sceneName": "BRB" })).await;

        assert_eq!(status_code(&set), json!(STATUS_STUDIO_MODE_NOT_ACTIVE));
    }

    #[tokio::test]
    async fn set_without_flag_answers_missing_field() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut socket = identified(&fake, None).await;

        let missing_flag = request(&mut socket, "SetStudioModeEnabled", json!({})).await;

        assert_eq!(status_code(&missing_flag), json!(300));
    }
}

mod preview {
    use super::*;

    #[tokio::test]
    async fn refused_set_pushes_nothing() {
        let fake = FakeObs::start(with_password()).await.unwrap();
        let mut socket = identified(&fake, None).await;

        set_preview(&mut socket, json!({ "sceneName": "BRB" })).await;

        assert_eq!(pushed_types(&fake), Vec::<String>::new());
    }

    #[tokio::test]
    async fn set_succeeds_in_studio_mode() {
        let (_fake, mut socket) = studio_session().await;

        let set = set_preview(&mut socket, json!({ "sceneName": "BRB" })).await;

        assert_eq!(status_code(&set), json!(100));
    }

    #[tokio::test]
    async fn set_pushes_change() {
        let (fake, mut socket) = studio_session().await;

        set_preview(&mut socket, json!({ "sceneName": "BRB" })).await;

        let events = fake.ledger().events;
        assert_eq!(
            events
                .last()
                .map(|event| (event.event_type.clone(), event.data["sceneName"].clone())),
            Some(("CurrentPreviewSceneChanged".to_owned(), json!("BRB")))
        );
    }

    #[tokio::test]
    async fn get_returns_set_scene() {
        let (_fake, mut socket) = studio_session().await;
        set_preview(&mut socket, json!({ "sceneName": "BRB" })).await;

        let preview = request(&mut socket, "GetCurrentPreviewScene", json!({})).await;

        assert_eq!(preview["responseData"]["currentPreviewSceneName"], "BRB");
    }

    #[tokio::test]
    async fn set_keeps_program_scene() {
        let (fake, mut socket) = studio_session().await;

        set_preview(&mut socket, json!({ "sceneName": "BRB" })).await;

        assert_eq!(fake.current_scene().as_deref(), Some("Main"));
    }

    #[rstest]
    #[case::missing_scene_name(json!({}), 300)]
    #[case::unknown_scene(json!({ "sceneName": "Nope" }), 600)]
    #[tokio::test]
    async fn set_refuses(#[case] data: Value, #[case] expected: u16) {
        let (_fake, mut socket) = studio_session().await;

        let refused = set_preview(&mut socket, data).await;

        assert_eq!(status_code(&refused), json!(expected));
    }
}
