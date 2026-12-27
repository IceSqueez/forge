use forge_events::test_support::CapturingPublisher;
use forge_vtube::vocabulary::event_kinds as vtube_kinds;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use forge_emulator::EmulatorError;
use forge_emulator::fakes::vtube::{
    FakeModel, FakeVTube, FakeVTubeConfig, HOTKEY_TRIGGERED_EVENT, ITEM_EVENT, MODEL_LOADED_EVENT,
    TokenCheck, VTubeLedger, hotkey_id, model_id,
};
use forge_events::{Event, EventPublisher};
use forge_storage::CredentialsRepo;
use forge_vtube::{
    AngleRelativeTo, FadeMode, ItemLoad, ItemMove, ItemPin, ItemPlacement, ModelMove, ModelTint,
    SizeRelativeTo, VTubeClient, VTubeConfig, VTubeSink, VertexPinType, probe_connection,
};
use futures_util::{SinkExt, StreamExt};
use rstest::rstest;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::support;

use forge_storage::test_support::MemoryCredentials;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const TOKEN: &str = "vtube-fake-token-3f9a";
const WAIT: Duration = Duration::from_secs(30);
const AVATAR: &str = "Avatar";
const SPARE: &str = "Spare";
const WAVE: &str = "Wave";
const BLUSH: &str = "Blush.exp3.json";
const STAR: &str = "star.png";

static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

type StudioStep = fn(&FakeVTube) -> Result<usize, EmulatorError>;

fn config() -> FakeVTubeConfig {
    FakeVTubeConfig {
        token: TOKEN.to_owned(),
        models: vec![
            FakeModel {
                name: AVATAR.to_owned(),
                hotkeys: vec![WAVE.to_owned(), "Spin".to_owned()],
                expressions: vec![BLUSH.to_owned()],
            },
            FakeModel {
                name: SPARE.to_owned(),
                hotkeys: Vec::new(),
                expressions: Vec::new(),
            },
        ],
        items: vec![STAR.to_owned()],
        ..FakeVTubeConfig::default()
    }
}

async fn start() -> FakeVTube {
    FakeVTube::start(config()).await.unwrap()
}

async fn open(fake: &FakeVTube) -> Socket {
    tokio_tungstenite::connect_async(fake.url())
        .await
        .unwrap()
        .0
}

async fn next_frame(socket: &mut Socket) -> Option<Value> {
    loop {
        match timeout(WAIT, socket.next()).await.ok()?? {
            Ok(Message::Text(text)) => return serde_json::from_str(text.as_str()).ok(),
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

async fn send_text(socket: &mut Socket, text: String) {
    socket.send(Message::Text(text.into())).await.unwrap();
}

fn envelope(message_type: &str, request_id: &str, data: Value) -> Value {
    json!({
        "apiName": "VTubeStudioPublicAPI",
        "apiVersion": "1.0",
        "requestID": request_id,
        "messageType": message_type,
        "data": data,
    })
}

async fn reply_to(socket: &mut Socket, request_id: &str) -> Value {
    loop {
        let frame = next_frame(socket).await.expect("a reply frame");
        if frame["requestID"] == request_id {
            return frame;
        }
    }
}

async fn call(socket: &mut Socket, message_type: &str, data: Value) -> Value {
    let request_id = format!("req-{}", NEXT_REQUEST.fetch_add(1, Ordering::Relaxed));
    send_text(
        socket,
        envelope(message_type, &request_id, data).to_string(),
    )
    .await;
    reply_to(socket, &request_id).await
}

fn error_id(reply: &Value) -> Option<i64> {
    (reply["messageType"] == "APIError").then(|| reply["data"]["errorID"].as_i64().unwrap())
}

async fn authenticate(socket: &mut Socket, token: &str) -> Value {
    call(
        socket,
        "AuthenticationRequest",
        json!({ "pluginName": "forge", "pluginDeveloper": "forge", "authenticationToken": token }),
    )
    .await
}

async fn authed(fake: &FakeVTube) -> Socket {
    let mut socket = open(fake).await;
    let reply = authenticate(&mut socket, TOKEN).await;
    assert_eq!(reply["data"]["authenticated"], true, "{reply}");
    socket
}

async fn subscribe(socket: &mut Socket, event_name: &str) {
    let reply = call(
        socket,
        "EventSubscriptionRequest",
        json!({ "eventName": event_name, "subscribe": true }),
    )
    .await;
    assert_eq!(error_id(&reply), None, "{reply}");
}

async fn next_event(socket: &mut Socket, event_name: &str) -> Value {
    loop {
        let frame = next_frame(socket)
            .await
            .unwrap_or_else(|| panic!("no {event_name} arrived"));
        if frame["messageType"] == event_name {
            return frame["data"].clone();
        }
    }
}

async fn wait_ledger<T>(
    fake: &FakeVTube,
    probe: impl FnMut(&VTubeLedger) -> Option<T>,
) -> Result<T, EmulatorError> {
    fake.wait_for("ledger state", WAIT, probe).await
}

struct Forge {
    client: Arc<VTubeClient>,
    events: Arc<CapturingPublisher>,
    credentials: Arc<MemoryCredentials>,
}

async fn forge_with_token(fake: &FakeVTube, token: &str) -> Forge {
    let credentials = Arc::new(MemoryCredentials::default());
    forge_vtube::credentials::store(&*credentials, token, support::LOOPBACK, fake.port(), false)
        .await
        .unwrap();
    let events = Arc::new(CapturingPublisher::default());
    let client = forge_vtube::credentials::load_and_connect(
        &*credentials,
        Arc::clone(&events) as Arc<dyn EventPublisher>,
        Arc::clone(&credentials) as Arc<dyn CredentialsRepo>,
    )
    .await
    .unwrap();
    Forge {
        client,
        events,
        credentials,
    }
}

fn is_connected(event: &Event) -> bool {
    event.kind == vtube_kinds::CONNECTION_CHANGED && event.payload["is_connected"] == true
}

async fn event_within(
    events: &CapturingPublisher,
    matches: impl FnMut(&Event) -> bool,
) -> Option<Event> {
    timeout(WAIT, events.wait_for(matches)).await.ok()
}

async fn connected_forge(fake: &FakeVTube) -> Forge {
    let forge = forge_with_token(fake, TOKEN).await;
    event_within(&forge.events, is_connected)
        .await
        .expect("forge connects to the fake VTube Studio");
    wait_ledger(fake, |ledger| {
        ledger
            .requests
            .iter()
            .any(|request| request.message_type == "FaceFoundRequest")
            .then_some(())
    })
    .await
    .unwrap();
    forge
}

async fn refusal_of(socket: &mut Socket, message_type: &str, data: Value) -> Option<i64> {
    error_id(&call(socket, message_type, data).await)
}

fn no_step(_: &FakeVTube) -> Result<usize, EmulatorError> {
    Ok(0)
}

mod forge_client {
    use super::*;

    #[tokio::test]
    async fn authenticates_with_stored_token() {
        let fake = start().await;
        let forge = connected_forge(&fake).await;

        let session = wait_ledger(&fake, |ledger| ledger.live_sessions().next().cloned())
            .await
            .unwrap();

        assert_eq!(
            (session.authentication, session.token_requested),
            (TokenCheck::Accepted, false)
        );
        forge.client.shutdown().await;
    }

    #[rstest]
    #[case::model_loaded("ModelLoadedEvent")]
    #[case::model_config_changed("ModelConfigChangedEvent")]
    #[case::hotkey_triggered("HotkeyTriggeredEvent")]
    #[case::tracking_status_changed("TrackingStatusChangedEvent")]
    #[case::item("ItemEvent")]
    #[tokio::test]
    async fn subscribes_to_mapped_event(#[case] event: &str) {
        let fake = start().await;
        let forge = connected_forge(&fake).await;

        let session = wait_ledger(&fake, |ledger| ledger.live_sessions().next().cloned())
            .await
            .unwrap();

        assert!(
            session.subscriptions.iter().any(|known| known == event),
            "{event} missing from {:?}",
            session.subscriptions
        );
        forge.client.shutdown().await;
    }

    #[tokio::test]
    async fn revoked_token_clears_only_stored_token() {
        let fake = start().await;
        let forge = forge_with_token(&fake, "a-revoked-token").await;

        let reported = event_within(&forge.events, |event| {
            event.kind == vtube_kinds::CONNECTION_CHANGED
                && event.payload["reason"] == "auth_required"
        })
        .await;

        assert!(reported.is_some(), "forge never reported auth_required");
        assert_eq!(
            fake.ledger().sessions[0].authentication,
            TokenCheck::Rejected
        );
        let saved = forge_vtube::credentials::load(&*forge.credentials)
            .await
            .unwrap()
            .expect("the endpoint stays stored");
        assert_eq!(
            (saved.token.expose(), saved.host.as_str(), saved.port),
            ("", support::LOOPBACK, fake.port())
        );
        forge.client.shutdown().await;
    }

    #[tokio::test]
    async fn answers_every_sub_action_request() {
        let fake = start().await;
        let forge = connected_forge(&fake).await;
        let sink: &dyn VTubeSink = &*forge.client;

        let instance = sink
            .load_item(&ItemLoad {
                file_name: STAR,
                placement: ItemPlacement {
                    x: Some(0.1),
                    y: Some(0.2),
                    ..ItemPlacement::default()
                },
                fade_time: None,
                unload_on_disconnect: true,
            })
            .await
            .unwrap()
            .instance_id;
        let outcomes = [
            ("hotkey", sink.trigger_hotkey(WAVE).await.map(drop)),
            (
                "expression",
                sink.set_expression(BLUSH, true).await.map(drop),
            ),
            ("param", sink.set_param("MouthOpen", 0.5).await.map(drop)),
            ("reset", sink.deactivate_all_expressions().await.map(drop)),
            (
                "move model",
                sink.move_model(&ModelMove {
                    x: Some(0.1),
                    y: None,
                    rotation: None,
                    size: Some(-20.0),
                    time_in_seconds: 0.5,
                })
                .await
                .map(drop),
            ),
            (
                "move item",
                sink.move_item(&ItemMove {
                    item_instance_id: &instance,
                    placement: ItemPlacement {
                        x: Some(0.3),
                        ..ItemPlacement::default()
                    },
                    time_in_seconds: 0.5,
                    fade_mode: FadeMode::Linear,
                })
                .await
                .map(drop),
            ),
            ("current model", sink.get_current_model().await.map(drop)),
            ("hotkeys", sink.get_hotkeys().await.map(drop)),
            ("expressions", sink.get_expressions().await.map(drop)),
            ("parameters", sink.get_parameters().await.map(drop)),
            ("items", sink.get_items().await.map(drop)),
            (
                "pin",
                sink.pin_item(&ItemPin {
                    item_instance_id: &instance,
                    pin: true,
                    angle_relative_to: AngleRelativeTo::Model,
                    size_relative_to: SizeRelativeTo::World,
                    vertex_pin_type: VertexPinType::Center,
                    model_id: "",
                    art_mesh_id: "",
                    angle: 0.0,
                    size: 0.3,
                })
                .await
                .map(drop),
            ),
            (
                "tint",
                sink.tint_all_art_meshes(&ModelTint {
                    color_r: 255,
                    color_g: 128,
                    color_b: 0,
                    color_a: 255,
                    mix_with_scene_lighting: Some(1.0),
                })
                .await
                .map(drop),
            ),
            (
                "physics",
                sink.set_physics_override(1.5, 2.0).await.map(drop),
            ),
            ("unload items", sink.unload_all_items().await.map(drop)),
            ("load model", sink.load_model(&model_id(1)).await.map(drop)),
        ];

        let failed: Vec<String> = outcomes
            .iter()
            .filter_map(|(name, outcome)| outcome.as_ref().err().map(|e| format!("{name}: {e}")))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
        let refused: Vec<String> = fake
            .ledger()
            .requests
            .iter()
            .filter(|request| request.error_id.is_some())
            .map(|request| format!("{} {:?}", request.message_type, request.error_id))
            .collect();
        assert!(refused.is_empty(), "{refused:?}");
        forge.client.shutdown().await;
    }

    async fn forge_with_loaded_item(fake: &FakeVTube) -> Forge {
        let forge = connected_forge(fake).await;
        let sink: &dyn VTubeSink = &*forge.client;
        sink.load_item(&ItemLoad {
            file_name: STAR,
            placement: ItemPlacement::default(),
            fade_time: None,
            unload_on_disconnect: false,
        })
        .await
        .unwrap();
        forge
    }

    #[tokio::test]
    async fn hotkey_lookup_reads_fake_state() {
        let fake = start().await;
        let forge = forge_with_loaded_item(&fake).await;

        let hotkeys = forge.client.get_hotkeys().await.unwrap();

        assert_eq!(hotkeys.ids, [hotkey_id(0, 0), hotkey_id(0, 1)]);
        forge.client.shutdown().await;
    }

    #[tokio::test]
    async fn item_lookup_reads_fake_state() {
        let fake = start().await;
        let forge = forge_with_loaded_item(&fake).await;

        let items = forge.client.get_items().await.unwrap();

        assert_eq!(items.file_names, [STAR]);
        forge.client.shutdown().await;
    }

    #[tokio::test]
    async fn current_model_lookup_reads_fake_state() {
        let fake = start().await;
        let forge = forge_with_loaded_item(&fake).await;

        let model = forge.client.get_current_model().await.unwrap();

        assert_eq!(model.name, AVATAR);
        forge.client.shutdown().await;
    }

    #[tokio::test]
    async fn triggered_hotkey_returns_as_event() {
        let fake = start().await;
        let forge = connected_forge(&fake).await;

        forge.client.trigger_hotkey(WAVE).await.unwrap();

        let event = event_within(&forge.events, |event| {
            event.kind == vtube_kinds::HOTKEY_TRIGGERED
        })
        .await
        .expect(vtube_kinds::HOTKEY_TRIGGERED);
        assert_eq!(
            (&event.payload["hotkey_name"], &event.payload["hotkey_id"]),
            (&json!(WAVE), &json!(hotkey_id(0, 0)))
        );
        forge.client.shutdown().await;
    }

    #[rstest]
    #[case::hotkey_triggered(
        no_step,
        |f: &FakeVTube| f.trigger_hotkey(WAVE),
        vtube_kinds::HOTKEY_TRIGGERED
    )]
    #[case::face_lost(no_step, |f: &FakeVTube| f.set_face_found(false), vtube_kinds::TRACKING_FACE_LOST)]
    #[case::face_found(
        |f: &FakeVTube| f.set_face_found(false),
        |f: &FakeVTube| f.set_face_found(true),
        vtube_kinds::TRACKING_FACE_FOUND
    )]
    #[case::item_added(no_step, |f: &FakeVTube| f.add_item(STAR), vtube_kinds::ITEM_ADDED)]
    #[case::item_removed(
        |f: &FakeVTube| f.add_item(STAR),
        |f: &FakeVTube| f.remove_item(STAR),
        vtube_kinds::ITEM_REMOVED
    )]
    #[case::model_config_changed(
        no_step,
        |f: &FakeVTube| f.change_model_config(),
        vtube_kinds::MODEL_CONFIG_CHANGED
    )]
    #[case::model_unloaded(no_step, |f: &FakeVTube| f.unload_model(), vtube_kinds::MODEL_UNLOADED)]
    #[tokio::test]
    async fn studio_change_reaches_forge_as_event(
        #[case] setup: StudioStep,
        #[case] change: StudioStep,
        #[case] kind: &str,
    ) {
        let fake = start().await;
        let forge = connected_forge(&fake).await;
        setup(&fake).unwrap();

        let delivered = change(&fake).unwrap();

        let published = event_within(&forge.events, |event| event.kind == kind)
            .await
            .is_some();
        assert_eq!(
            (delivered, published),
            (1, true),
            "(sessions reached, published {kind})"
        );
        forge.client.shutdown().await;
    }

    #[tokio::test]
    async fn studio_model_load_reaches_forge_as_event() {
        let fake = start().await;
        let forge = connected_forge(&fake).await;
        fake.unload_model().unwrap();

        fake.load_model(AVATAR).unwrap();

        assert!(
            event_within(&forge.events, |event| event.kind
                == vtube_kinds::MODEL_LOADED
                && event.payload["model_name"] == AVATAR)
            .await
            .is_some()
        );
        forge.client.shutdown().await;
    }

    #[tokio::test]
    async fn expression_poll_reports_studio_activation() {
        let fake = start().await;
        let forge = connected_forge(&fake).await;
        wait_ledger(&fake, |ledger| {
            ledger
                .requests
                .iter()
                .any(|request| {
                    request.message_type == "ExpressionStateRequest"
                        && request.data["details"] == false
                })
                .then_some(())
        })
        .await
        .unwrap();

        fake.set_expression(BLUSH, true).unwrap();

        let event = event_within(&forge.events, |event| {
            event.kind == vtube_kinds::EXPRESSION_STATE_CHANGED
        })
        .await
        .expect(vtube_kinds::EXPRESSION_STATE_CHANGED);
        assert_eq!(
            (
                &event.payload["expression_file"],
                &event.payload["is_active"]
            ),
            (&json!(BLUSH), &json!(true))
        );
        forge.client.shutdown().await;
    }
}

mod probe {
    use super::*;

    async fn probe_fake() -> forge_vtube::VTubeProbeResult {
        let fake = start().await;
        probe_connection(&VTubeConfig {
            endpoint: format!("ws://{}:{}/", support::LOOPBACK, fake.port()),
            ..VTubeConfig::default()
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn reads_studio_version() {
        assert!(!probe_fake().await.vtube_studio_version.is_empty());
    }

    #[tokio::test]
    async fn reports_session_unauthenticated() {
        assert!(!probe_fake().await.already_authenticated);
    }
}

mod api_state {
    use super::*;

    #[rstest]
    #[case::before_token(false, false)]
    #[case::after_token(true, true)]
    #[tokio::test]
    async fn reports_authentication(#[case] authenticate_first: bool, #[case] expected: bool) {
        let fake = start().await;
        let mut socket = open(&fake).await;
        if authenticate_first {
            authenticate(&mut socket, TOKEN).await;
        }

        let reply = call(&mut socket, "APIStateRequest", json!({})).await;

        assert_eq!(
            (
                reply["messageType"].as_str(),
                reply["data"]["currentSessionAuthenticated"].as_bool()
            ),
            (Some("APIStateResponse"), Some(expected))
        );
    }
}

mod auth {
    use super::*;

    #[tokio::test]
    async fn refuses_plugin_request_before_authentication() {
        let fake = start().await;
        let mut socket = open(&fake).await;

        let refusal = refusal_of(&mut socket, "CurrentModelRequest", json!({})).await;

        assert_eq!(refusal, Some(8));
    }

    #[tokio::test]
    async fn answers_plugin_request_after_authentication() {
        let fake = start().await;
        let mut socket = open(&fake).await;
        authenticate(&mut socket, TOKEN).await;

        let reply = call(&mut socket, "CurrentModelRequest", json!({})).await;

        assert_eq!(
            (error_id(&reply), &reply["data"]["modelName"]),
            (None, &json!(AVATAR))
        );
    }

    #[tokio::test]
    async fn answers_wrong_token_unauthenticated() {
        let fake = start().await;
        let mut socket = open(&fake).await;

        let reply = authenticate(&mut socket, "not-the-token").await;

        assert_eq!(
            (
                reply["messageType"].as_str(),
                reply["data"]["authenticated"].as_bool()
            ),
            (Some("AuthenticationResponse"), Some(false))
        );
    }

    #[tokio::test]
    async fn refuses_plugin_request_after_wrong_token() {
        let fake = start().await;
        let mut socket = open(&fake).await;
        authenticate(&mut socket, "not-the-token").await;

        let refusal = refusal_of(&mut socket, "HotkeysInCurrentModelRequest", json!({})).await;

        assert_eq!(refusal, Some(8));
    }

    #[tokio::test]
    async fn records_wrong_token_rejected() {
        let fake = start().await;
        let mut socket = open(&fake).await;

        authenticate(&mut socket, "not-the-token").await;

        assert_eq!(
            fake.ledger().sessions[0].authentication,
            TokenCheck::Rejected
        );
    }

    #[rstest]
    #[case::token("authenticationToken", 100)]
    #[case::plugin_name("pluginName", 101)]
    #[case::plugin_developer("pluginDeveloper", 102)]
    #[tokio::test]
    async fn refuses_missing_field(#[case] missing: &str, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = open(&fake).await;
        let mut data = json!({
            "pluginName": "forge",
            "pluginDeveloper": "forge",
            "authenticationToken": TOKEN,
        });
        data.as_object_mut().unwrap().remove(missing);

        let refusal = refusal_of(&mut socket, "AuthenticationRequest", data).await;

        assert_eq!(refusal, Some(expected));
    }
}

mod token {
    use super::*;

    async fn request_token(approve: bool, name: &str, developer: &str) -> (FakeVTube, Value) {
        let fake = FakeVTube::start(FakeVTubeConfig {
            approve_token_requests: approve,
            ..config()
        })
        .await
        .unwrap();
        let mut socket = open(&fake).await;

        let reply = call(
            &mut socket,
            "AuthenticationTokenRequest",
            json!({ "pluginName": name, "pluginDeveloper": developer }),
        )
        .await;

        (fake, reply)
    }

    #[tokio::test]
    async fn grants_configured_token() {
        let (_fake, reply) = request_token(true, "forge", "forge").await;

        assert_eq!(
            (error_id(&reply), &reply["data"]["authenticationToken"]),
            (None, &json!(TOKEN))
        );
    }

    #[tokio::test]
    async fn denies_when_configured_to_deny() {
        let (_fake, reply) = request_token(false, "forge", "forge").await;

        assert_eq!(error_id(&reply), Some(50));
    }

    #[rstest]
    #[case::granted(true)]
    #[case::denied(false)]
    #[tokio::test]
    async fn records_token_request(#[case] approve: bool) {
        let (fake, _reply) = request_token(approve, "forge", "forge").await;

        assert!(fake.ledger().sessions[0].token_requested);
    }

    #[rstest]
    #[case::shortest_names("abc".to_owned(), "abc".to_owned(), None)]
    #[case::longest_names("x".repeat(32), "x".repeat(32), None)]
    #[case::short_plugin_name("ab".to_owned(), "abc".to_owned(), Some(52))]
    #[case::long_plugin_name("x".repeat(33), "abc".to_owned(), Some(52))]
    #[case::short_developer("abc".to_owned(), "ab".to_owned(), Some(53))]
    #[case::long_developer("abc".to_owned(), "x".repeat(33), Some(53))]
    #[tokio::test]
    async fn name_length_follows_spec(
        #[case] name: String,
        #[case] developer: String,
        #[case] expected: Option<i64>,
    ) {
        let (_fake, reply) = request_token(true, &name, &developer).await;

        assert_eq!(error_id(&reply), expected);
    }
}

mod envelope {
    use super::*;

    fn api_state_with(field: &str, value: Value) -> String {
        let mut frame = envelope("APIStateRequest", "env", json!({}));
        frame[field] = value;
        frame.to_string()
    }

    fn api_state_without_type() -> String {
        let mut frame = envelope("APIStateRequest", "env", json!({}));
        frame.as_object_mut().unwrap().remove("messageType");
        frame.to_string()
    }

    #[rstest]
    #[case::not_json("{ not json".to_owned(), 2)]
    #[case::foreign_api_name(api_state_with("apiName", json!("SomeOtherAPI")), 3)]
    #[case::unknown_api_version(api_state_with("apiVersion", json!("2.0")), 4)]
    #[case::request_id_over_limit(api_state_with("requestID", json!("r".repeat(65))), 5)]
    #[case::empty_request_id(api_state_with("requestID", json!("")), 5)]
    #[case::no_message_type(api_state_without_type(), 6)]
    #[tokio::test]
    async fn answers_spec_error_id_for_malformed(#[case] text: String, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = open(&fake).await;

        send_text(&mut socket, text).await;
        let reply = next_frame(&mut socket).await.unwrap();

        assert_eq!(error_id(&reply), Some(expected), "{reply}");
    }

    #[tokio::test]
    async fn echoes_longest_request_id() {
        let fake = start().await;
        let mut socket = open(&fake).await;
        let request_id = "r".repeat(64);

        send_text(
            &mut socket,
            envelope("APIStateRequest", &request_id, json!({})).to_string(),
        )
        .await;
        let reply = next_frame(&mut socket).await.unwrap();

        assert_eq!(
            (reply["requestID"].as_str(), error_id(&reply)),
            (Some(request_id.as_str()), None)
        );
    }

    #[tokio::test]
    async fn refuses_unknown_request_type() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "NoSuchRequest", json!({})).await;

        assert_eq!(refusal, Some(7));
    }
}

mod events {
    use super::*;

    #[tokio::test]
    async fn refuses_subscription_before_authentication() {
        let fake = start().await;
        let mut anonymous = open(&fake).await;

        let refusal = refusal_of(
            &mut anonymous,
            "EventSubscriptionRequest",
            json!({ "eventName": HOTKEY_TRIGGERED_EVENT, "subscribe": true }),
        )
        .await;

        assert_eq!(refusal, Some(8));
    }

    #[tokio::test]
    async fn reach_only_subscribed_session() {
        let fake = start().await;
        let mut subscriber = authed(&fake).await;
        subscribe(&mut subscriber, HOTKEY_TRIGGERED_EVENT).await;
        let _bystander = authed(&fake).await;
        let _anonymous = open(&fake).await;

        let delivered = fake.trigger_hotkey(WAVE).unwrap();

        assert_eq!(delivered, 1);
    }

    #[tokio::test]
    async fn hotkey_event_carries_studio_trigger() {
        let fake = start().await;
        let mut subscriber = authed(&fake).await;
        subscribe(&mut subscriber, HOTKEY_TRIGGERED_EVENT).await;

        fake.trigger_hotkey(WAVE).unwrap();
        let event = next_event(&mut subscriber, HOTKEY_TRIGGERED_EVENT).await;

        assert_eq!(
            (
                &event["hotkeyName"],
                &event["hotkeyTriggeredByAPI"],
                &event["modelID"]
            ),
            (&json!(WAVE), &json!(false), &json!(model_id(0)))
        );
    }

    #[tokio::test]
    async fn unsubscribe_without_name_drops_all() {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        subscribe(&mut socket, HOTKEY_TRIGGERED_EVENT).await;
        subscribe(&mut socket, ITEM_EVENT).await;

        let reply = call(
            &mut socket,
            "EventSubscriptionRequest",
            json!({ "subscribe": false }),
        )
        .await;

        assert_eq!(
            (
                reply["data"]["subscribedEventCount"].as_i64(),
                fake.trigger_hotkey(WAVE).unwrap()
            ),
            (Some(0), 0)
        );
    }

    #[tokio::test]
    async fn refuses_unknown_event() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(
            &mut socket,
            "EventSubscriptionRequest",
            json!({ "eventName": "NoSuchEvent", "subscribe": true }),
        )
        .await;

        assert_eq!(refusal, Some(950));
    }
}

mod hotkey {
    use super::*;

    #[rstest]
    #[case::id(hotkey_id(0, 0))]
    #[case::name_any_case("wave".to_owned())]
    #[tokio::test]
    async fn trigger_matches_hotkey(#[case] requested: String) {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let reply = call(
            &mut socket,
            "HotkeyTriggerRequest",
            json!({ "hotkeyID": requested }),
        )
        .await;

        assert_eq!(reply["data"]["hotkeyID"], hotkey_id(0, 0));
    }

    #[tokio::test]
    async fn trigger_echoes_api_triggered_event() {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        subscribe(&mut socket, HOTKEY_TRIGGERED_EVENT).await;

        call(
            &mut socket,
            "HotkeyTriggerRequest",
            json!({ "hotkeyID": hotkey_id(0, 0) }),
        )
        .await;
        let event = next_event(&mut socket, HOTKEY_TRIGGERED_EVENT).await;

        assert_eq!(event["hotkeyTriggeredByAPI"], true);
    }

    #[rstest]
    #[case::unknown_hotkey(
        json!({ "hotkeyID": "NoSuchHotkey" }),
        forge_emulator::fakes::vtube::ERROR_HOTKEY_NOT_FOUND
    )]
    #[case::unknown_item(
        json!({ "hotkeyID": WAVE, "itemInstanceID": "missing" }),
        forge_emulator::fakes::vtube::ERROR_HOTKEY_LIVE2D_ITEM_NOT_FOUND
    )]
    #[tokio::test]
    async fn refuses_trigger(#[case] data: Value, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "HotkeyTriggerRequest", data).await;

        assert_eq!(refusal, Some(expected));
    }
}

mod no_model {
    use super::*;

    #[rstest]
    #[case::model_move(
        "MoveModelRequest",
        json!({ "timeInSeconds": 0.0, "valuesAreRelativeToModel": false }),
        300
    )]
    #[case::color_tint("ColorTintRequest", json!({}), 250)]
    #[case::physics("SetCurrentModelPhysicsRequest", json!({}), 700)]
    #[case::hotkey(
        "HotkeyTriggerRequest",
        json!({ "hotkeyID": WAVE }),
        forge_emulator::fakes::vtube::ERROR_HOTKEY_NO_MODEL_LOADED
    )]
    #[case::expression(
        "ExpressionActivationRequest",
        json!({ "expressionFile": BLUSH, "active": true }),
        652
    )]
    #[tokio::test]
    async fn refuses_model_request(
        #[case] request: &str,
        #[case] data: Value,
        #[case] expected: i64,
    ) {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        fake.unload_model().unwrap();

        let refusal = refusal_of(&mut socket, request, data).await;

        assert_eq!(refusal, Some(expected));
    }

    #[tokio::test]
    async fn current_model_reports_none() {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        fake.unload_model().unwrap();

        let current = call(&mut socket, "CurrentModelRequest", json!({})).await;

        assert_eq!(
            (
                &current["data"]["modelLoaded"],
                &current["data"]["modelName"]
            ),
            (&json!(false), &json!(""))
        );
    }
}

mod model {
    use super::*;

    async fn spare_load(socket: &mut Socket) -> Value {
        call(
            socket,
            "ModelLoadRequest",
            json!({ "modelID": model_id(1) }),
        )
        .await
    }

    #[tokio::test]
    async fn load_answers_loaded_model_id() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let reply = spare_load(&mut socket).await;

        assert_eq!(reply["data"]["modelID"], model_id(1));
    }

    #[tokio::test]
    async fn load_pushes_unload_then_load() {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        subscribe(&mut socket, MODEL_LOADED_EVENT).await;

        spare_load(&mut socket).await;
        let first = next_event(&mut socket, MODEL_LOADED_EVENT).await;
        let second = next_event(&mut socket, MODEL_LOADED_EVENT).await;

        assert_eq!(
            [
                (&first["modelName"], &first["modelLoaded"]),
                (&second["modelName"], &second["modelLoaded"]),
            ],
            [
                (&json!(AVATAR), &json!(false)),
                (&json!(SPARE), &json!(true))
            ]
        );
    }

    #[tokio::test]
    async fn load_switches_current_model() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        spare_load(&mut socket).await;

        assert_eq!(fake.current_model().as_deref(), Some(SPARE));
    }

    #[tokio::test]
    async fn empty_id_unloads() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "ModelLoadRequest", json!({ "modelID": "" })).await;

        assert_eq!((refusal, fake.current_model()), (None, None));
    }

    #[rstest]
    #[case::unknown_id(json!({ "modelID": "ffffffffffffffffffffffffffffffff" }), 152)]
    #[case::missing_id(json!({}), 150)]
    #[tokio::test]
    async fn refuses_load(#[case] data: Value, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "ModelLoadRequest", data).await;

        assert_eq!(refusal, Some(expected));
    }
}

mod expression {
    use super::*;

    async fn activate_blush(socket: &mut Socket) {
        let refusal = refusal_of(
            socket,
            "ExpressionActivationRequest",
            json!({ "expressionFile": BLUSH, "active": true }),
        )
        .await;
        assert_eq!(refusal, None);
    }

    #[tokio::test]
    async fn activation_flips_listed_state() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        activate_blush(&mut socket).await;
        let state = call(
            &mut socket,
            "ExpressionStateRequest",
            json!({ "details": false, "expressionFile": BLUSH }),
        )
        .await;

        let listed = &state["data"]["expressions"][0];
        assert_eq!(
            (&listed["active"], &listed["name"]),
            (&json!(true), &json!("Blush"))
        );
    }

    #[tokio::test]
    async fn activation_flips_studio_state() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        activate_blush(&mut socket).await;

        assert_eq!(fake.expression_active(BLUSH), Some(true));
    }

    #[rstest]
    #[case::activation_without_suffix("ExpressionActivationRequest", "Blush.json", 650)]
    #[case::activation_unknown_file("ExpressionActivationRequest", "Missing.exp3.json", 651)]
    #[case::state_without_suffix("ExpressionStateRequest", "Blush.json", 600)]
    #[case::state_unknown_file("ExpressionStateRequest", "Missing.exp3.json", 601)]
    #[tokio::test]
    async fn refuses_bad_file(#[case] request: &str, #[case] file: &str, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(
            &mut socket,
            request,
            json!({ "expressionFile": file, "active": true }),
        )
        .await;

        assert_eq!(refusal, Some(expected));
    }
}

mod item {
    use super::*;

    fn placed_load() -> Value {
        json!({ "fileName": STAR, "positionX": 0.25, "positionY": -0.5, "order": 4 })
    }

    async fn list_in_scene(socket: &mut Socket, filter: Value) -> Value {
        let mut data = json!({ "includeItemInstancesInScene": true });
        if !filter.is_null() {
            data["onlyItemsWithInstanceID"] = filter;
        }
        call(socket, "ItemListRequest", data).await
    }

    #[tokio::test]
    async fn load_places_in_scene() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        call(&mut socket, "ItemLoadRequest", placed_load()).await;
        let list = list_in_scene(&mut socket, Value::Null).await;

        assert_eq!(
            (
                &list["data"]["itemsInSceneCount"],
                &list["data"]["itemInstancesInScene"][0]["order"]
            ),
            (&json!(1), &json!(4))
        );
    }

    #[tokio::test]
    async fn load_pushes_added() {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        subscribe(&mut socket, ITEM_EVENT).await;

        let reply = call(&mut socket, "ItemLoadRequest", placed_load()).await;
        let event = next_event(&mut socket, ITEM_EVENT).await;

        assert_eq!(
            (
                &event["itemEventType"],
                &event["itemInstanceID"],
                &event["itemPosition"]
            ),
            (
                &json!("Added"),
                &reply["data"]["instanceID"],
                &json!({ "x": 0.25, "y": -0.5 })
            )
        );
    }

    #[rstest]
    #[case::missing_file_name(json!({}), 750)]
    #[case::unknown_file(json!({ "fileName": "nope.png" }), 751)]
    #[case::custom_data_without_permission(
        json!({ "fileName": STAR, "customDataBase64": "iVBORw0K" }),
        9
    )]
    #[case::order_taken(json!({ "fileName": STAR, "order": 4, "failIfOrderTaken": true }), 756)]
    #[case::size_over_limit(json!({ "fileName": STAR, "size": 1.01 }), 757)]
    #[case::position_past_edge(json!({ "fileName": STAR, "positionX": -1000.5 }), 757)]
    #[case::fade_over_limit(json!({ "fileName": STAR, "fadeTime": 2.01 }), 757)]
    #[tokio::test]
    async fn refuses_load(#[case] data: Value, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        call(
            &mut socket,
            "ItemLoadRequest",
            json!({ "fileName": STAR, "order": 4 }),
        )
        .await;

        let refusal = refusal_of(&mut socket, "ItemLoadRequest", data).await;

        assert_eq!(refusal, Some(expected));
    }

    #[tokio::test]
    async fn load_at_taken_order_uses_next_free() {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        let load = || json!({ "fileName": STAR, "order": 4, "size": 1.0, "positionX": 1000.0 });

        call(&mut socket, "ItemLoadRequest", load()).await;
        let second = call(&mut socket, "ItemLoadRequest", load()).await;
        let list = list_in_scene(&mut socket, second["data"]["instanceID"].clone()).await;

        assert_eq!(
            (
                error_id(&second),
                &list["data"]["itemInstancesInScene"][0]["order"]
            ),
            (None, &json!(5))
        );
    }

    async fn scene_with_streamer_and_plugin_item(fake: &FakeVTube) -> Socket {
        let mut socket = authed(fake).await;
        fake.add_item(STAR).unwrap();
        call(&mut socket, "ItemLoadRequest", json!({ "fileName": STAR })).await;
        socket
    }

    #[tokio::test]
    async fn unload_all_empties_scene() {
        let fake = start().await;
        let mut socket = scene_with_streamer_and_plugin_item(&fake).await;

        let reply = call(
            &mut socket,
            "ItemUnloadRequest",
            json!({ "unloadAllInScene": true }),
        )
        .await;

        assert_eq!(
            (
                reply["data"]["unloadedItems"].as_array().map(Vec::len),
                fake.items_in_scene().is_empty()
            ),
            (Some(2), true)
        );
    }

    #[tokio::test]
    async fn unload_all_pushes_each_removed() {
        let fake = start().await;
        let mut socket = scene_with_streamer_and_plugin_item(&fake).await;
        subscribe(&mut socket, ITEM_EVENT).await;

        call(
            &mut socket,
            "ItemUnloadRequest",
            json!({ "unloadAllInScene": true }),
        )
        .await;
        let first = next_event(&mut socket, ITEM_EVENT).await;
        let second = next_event(&mut socket, ITEM_EVENT).await;

        assert_eq!(
            (&first["itemEventType"], &second["itemEventType"]),
            (&json!("Removed"), &json!("Removed"))
        );
    }

    #[tokio::test]
    async fn unload_own_keeps_streamer_items() {
        let fake = start().await;
        let mut socket = scene_with_streamer_and_plugin_item(&fake).await;

        let reply = call(
            &mut socket,
            "ItemUnloadRequest",
            json!({ "unloadAllLoadedByThisPlugin": true }),
        )
        .await;

        assert_eq!(
            (
                reply["data"]["unloadedItems"].as_array().map(Vec::len),
                fake.items_in_scene()
            ),
            (Some(1), vec![STAR.to_owned()])
        );
    }

    async fn loaded_instance(socket: &mut Socket) -> String {
        let loaded = call(socket, "ItemLoadRequest", json!({ "fileName": STAR })).await;
        loaded["data"]["instanceID"].as_str().unwrap().to_owned()
    }

    #[rstest]
    #[case::moved(|id: &str| json!({ "itemInstanceID": id, "fadeMode": "zip", "order": -1000 }), (true, -1))]
    #[case::unknown_item(|_: &str| json!({ "itemInstanceID": "missing" }), (false, 900))]
    #[case::unknown_fade_mode(|id: &str| json!({ "itemInstanceID": id, "fadeMode": "bounce" }), (false, 901))]
    #[case::order_out_of_range(|id: &str| json!({ "itemInstanceID": id, "order": 0 }), (false, 902))]
    #[tokio::test]
    async fn move_reports_item_outcome(
        #[case] entry: fn(&str) -> Value,
        #[case] expected: (bool, i64),
    ) {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        let instance = loaded_instance(&mut socket).await;

        let reply = call(
            &mut socket,
            "ItemMoveRequest",
            json!({ "itemsToMove": [entry(&instance)] }),
        )
        .await;

        let moved = &reply["data"]["movedItems"][0];
        assert_eq!(
            (moved["success"].as_bool(), moved["errorID"].as_i64()),
            (Some(expected.0), Some(expected.1))
        );
    }

    fn pin(instance: &str, info: Value, vertex: &str) -> Value {
        json!({
            "pin": true,
            "itemInstanceID": instance,
            "angleRelativeTo": "RelativeToModel",
            "sizeRelativeTo": "RelativeToWorld",
            "vertexPinType": vertex,
            "pinInfo": info,
        })
    }

    #[tokio::test]
    async fn pins_item_to_center() {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        let instance = loaded_instance(&mut socket).await;

        let refusal = refusal_of(
            &mut socket,
            "ItemPinRequest",
            pin(&instance, json!({}), "Center"),
        )
        .await;

        assert_eq!(refusal, None);
    }

    #[rstest]
    #[case::unknown_vertex_pin_type(|id: &str| pin(id, json!({}), "Corner"), 1051)]
    #[case::other_model(|id: &str| pin(id, json!({ "modelID": model_id(1) }), "Center"), 1052)]
    #[case::unknown_art_mesh(|id: &str| pin(id, json!({ "artMeshID": "hair" }), "Center"), 1053)]
    #[case::item_not_loaded(|_: &str| json!({ "pin": false, "itemInstanceID": "missing" }), 1050)]
    #[tokio::test]
    async fn refuses_pin(#[case] request: fn(&str) -> Value, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;
        let instance = loaded_instance(&mut socket).await;

        let refusal = refusal_of(&mut socket, "ItemPinRequest", request(&instance)).await;

        assert_eq!(refusal, Some(expected));
    }
}

mod parameter {
    use super::*;

    fn inject(value: Value) -> Value {
        json!({ "parameterValues": [value] })
    }

    #[tokio::test]
    async fn accepts_value_at_limit() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(
            &mut socket,
            "InjectParameterDataRequest",
            inject(json!({ "id": "MouthOpen", "value": 1_000_000.0 })),
        )
        .await;

        assert_eq!(refusal, None);
    }

    #[rstest]
    #[case::value_past_limit(inject(json!({ "id": "MouthOpen", "value": 1_000_000.5 })), 451)]
    #[case::weight_over_limit(
        inject(json!({ "id": "MouthOpen", "value": 0.0, "weight": 1.01 })),
        452
    )]
    #[case::unknown_parameter(inject(json!({ "id": "TailWag", "value": 0.0 })), 453)]
    #[case::no_values(json!({ "parameterValues": [] }), 450)]
    #[case::unknown_mode(
        json!({ "mode": "replace", "parameterValues": [{ "id": "MouthOpen", "value": 0.0 }] }),
        455
    )]
    #[tokio::test]
    async fn refuses_injection(#[case] data: Value, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "InjectParameterDataRequest", data).await;

        assert_eq!(refusal, Some(expected));
    }
}

mod tint {
    use super::*;

    fn tint(alpha: Value) -> Value {
        json!({
            "colorTint": { "colorR": 255, "colorG": 0, "colorB": 0, "colorA": alpha },
            "artMeshMatcher": { "tintAll": true },
        })
    }

    #[tokio::test]
    async fn accepts_channel_at_max() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "ColorTintRequest", tint(json!(255))).await;

        assert_eq!(refusal, None);
    }

    #[rstest]
    #[case::channel_over_max(tint(json!(256)), 252)]
    #[case::channel_below_zero(tint(json!(-1)), 252)]
    #[case::channel_missing(tint(Value::Null), 251)]
    #[case::matcher_missing(
        json!({ "colorTint": { "colorR": 1, "colorG": 1, "colorB": 1, "colorA": 1 } }),
        251
    )]
    #[tokio::test]
    async fn refuses_tint(#[case] data: Value, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "ColorTintRequest", data).await;

        assert_eq!(refusal, Some(expected));
    }
}

mod model_move {
    use super::*;

    #[tokio::test]
    async fn accepts_longest_duration() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(
            &mut socket,
            "MoveModelRequest",
            json!({ "timeInSeconds": 2.0, "valuesAreRelativeToModel": false }),
        )
        .await;

        assert_eq!(refusal, None);
    }

    #[rstest]
    #[case::duration_over_limit(
        json!({ "timeInSeconds": 2.1, "valuesAreRelativeToModel": false }),
        forge_emulator::fakes::vtube::ERROR_MOVE_MODEL_OUT_OF_RANGE
    )]
    #[case::no_relative_flag(
        json!({ "timeInSeconds": 0.5 }),
        forge_emulator::fakes::vtube::ERROR_MOVE_MODEL_MISSING_FIELDS
    )]
    #[tokio::test]
    async fn refuses_move(#[case] data: Value, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "MoveModelRequest", data).await;

        assert_eq!(refusal, Some(expected));
    }
}

mod physics {
    use super::*;

    fn strength(entry: Value) -> Value {
        json!({ "strengthOverrides": [entry], "windOverrides": [] })
    }

    #[tokio::test]
    async fn accepts_base_value_override() {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(
            &mut socket,
            "SetCurrentModelPhysicsRequest",
            strength(json!({ "id": "", "value": 1.5, "setBaseValue": true, "overrideSeconds": 2 })),
        )
        .await;

        assert_eq!(refusal, None);
    }

    #[rstest]
    #[case::unknown_group(
        strength(json!({ "id": "Hair", "value": 1.5, "setBaseValue": false, "overrideSeconds": 2 })),
        704
    )]
    #[case::no_value(
        strength(json!({ "id": "", "setBaseValue": true, "overrideSeconds": 2 })),
        705
    )]
    #[case::no_overrides(json!({ "strengthOverrides": [], "windOverrides": [] }), 703)]
    #[tokio::test]
    async fn refuses_override(#[case] data: Value, #[case] expected: i64) {
        let fake = start().await;
        let mut socket = authed(&fake).await;

        let refusal = refusal_of(&mut socket, "SetCurrentModelPhysicsRequest", data).await;

        assert_eq!(refusal, Some(expected));
    }
}

mod studio {
    use super::*;

    #[rstest]
    #[case::face_already_found(no_step, |f: &FakeVTube| f.set_face_found(true))]
    #[case::unknown_hotkey(no_step, |f: &FakeVTube| f.trigger_hotkey("Dance"))]
    #[case::model_already_loaded(no_step, |f: &FakeVTube| f.load_model(AVATAR))]
    #[case::unknown_model(no_step, |f: &FakeVTube| f.load_model("Ghost"))]
    #[case::expression_already_on(no_step, |f: &FakeVTube| f.set_expression(BLUSH, true))]
    #[case::unknown_item_file(no_step, |f: &FakeVTube| f.add_item("nope.png"))]
    #[case::item_already_removed(
        |f: &FakeVTube| f.remove_item(STAR),
        |f: &FakeVTube| f.remove_item(STAR)
    )]
    #[case::no_model_to_unload(|f: &FakeVTube| f.unload_model(), |f: &FakeVTube| f.unload_model())]
    #[case::no_model_to_configure(
        |f: &FakeVTube| f.unload_model(),
        |f: &FakeVTube| f.change_model_config()
    )]
    #[tokio::test]
    async fn refuses_change_not_applying_to_state(
        #[case] setup: StudioStep,
        #[case] change: StudioStep,
    ) {
        let fake = start().await;
        fake.add_item(STAR).unwrap();
        fake.set_expression(BLUSH, true).unwrap();
        setup(&fake).unwrap();

        let outcome = change(&fake);

        assert!(
            matches!(outcome, Err(EmulatorError::FakeVTubeRefused { .. })),
            "{outcome:?}"
        );
    }
}

mod lifecycle {
    use super::*;

    async fn offline_fake() -> FakeVTube {
        FakeVTube::start(FakeVTubeConfig {
            online_at_boot: false,
            ..config()
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn refuses_connections_while_offline() {
        let fake = offline_fake().await;

        let refused = tokio_tungstenite::connect_async(fake.url()).await;

        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn accepts_connections_after_going_online() {
        let fake = offline_fake().await;

        fake.go_online().await.unwrap();

        assert!(tokio_tungstenite::connect_async(fake.url()).await.is_ok());
    }

    #[tokio::test]
    async fn refuses_second_go_online() {
        let fake = offline_fake().await;
        fake.go_online().await.unwrap();

        assert!(fake.go_online().await.is_err(), "already online");
    }
}

mod config {
    use super::*;

    fn model(name: &str, hotkeys: &[&str], expressions: &[&str]) -> FakeModel {
        FakeModel {
            name: name.to_owned(),
            hotkeys: hotkeys.iter().map(|h| (*h).to_owned()).collect(),
            expressions: expressions.iter().map(|e| (*e).to_owned()).collect(),
        }
    }

    #[rstest]
    #[case::blank_token(FakeVTubeConfig { token: " ".to_owned(), ..config() })]
    #[case::token_over_limit(FakeVTubeConfig { token: "t".repeat(65), ..config() })]
    #[case::repeated_model(FakeVTubeConfig {
        models: vec![model("A", &[], &[]), model("A", &[], &[])],
        ..config()
    })]
    #[case::repeated_hotkey(FakeVTubeConfig {
        models: vec![model("A", &["Wave", "Wave"], &[])],
        ..config()
    })]
    #[case::expression_without_suffix(FakeVTubeConfig {
        models: vec![model("A", &[], &["Blush.json"])],
        ..config()
    })]
    #[case::unknown_current_model(FakeVTubeConfig {
        current_model: Some("Ghost".to_owned()),
        ..config()
    })]
    #[case::blank_item(FakeVTubeConfig { items: vec![String::new()], ..config() })]
    #[tokio::test]
    async fn refuses_invalid_before_listening(#[case] invalid: FakeVTubeConfig) {
        assert!(matches!(
            FakeVTube::start(invalid).await,
            Err(EmulatorError::InvalidFakeConfig { .. })
        ));
    }

    #[tokio::test]
    async fn accepts_longest_token() {
        let longest_token = FakeVTubeConfig {
            token: "t".repeat(64),
            ..config()
        };

        assert!(FakeVTube::start(longest_token).await.is_ok());
    }
}
