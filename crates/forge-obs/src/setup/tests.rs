use std::collections::BTreeSet;
use std::sync::Mutex;

use forge_events::ConnectionState;
use forge_events::test_support::CapturingPublisher;
use forge_storage::test_support::{MemoryCredentials, MemorySettings};
use forge_test_support::{HANG_GUARD, settle_until};
use forge_types::RecoverMutex;
use futures_util::{SinkExt, StreamExt};
use rstest::rstest;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::{ObsConnectConfig, ObsTiming};

const LOOPBACK: &str = "127.0.0.1";
const SAVED_PASSWORD: &str = "obs-setup-secret-9c8b7a";
const HELLO_OP: u64 = 0;
const IDENTIFY_OP: u64 = 1;
const IDENTIFIED_OP: u64 = 2;
const REQUEST_OP: u64 = 6;
const RESPONSE_OP: u64 = 7;
const OBS_SUCCESS: u16 = 100;
const OBS_RESOURCE_NOT_FOUND: u16 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotCall {
    Retire,
    Install,
}

#[derive(Default)]
struct RecordingSlot {
    live: Mutex<Option<Arc<ObsClient>>>,
    calls: Mutex<Vec<SlotCall>>,
}

impl RecordingSlot {
    fn calls(&self) -> Vec<SlotCall> {
        self.calls.lock_recover().clone()
    }

    fn installed(&self) -> Option<Arc<ObsClient>> {
        self.live.lock_recover().clone()
    }
}

#[async_trait]
impl ObsClientSlot for RecordingSlot {
    fn live(&self) -> Option<Arc<ObsClient>> {
        self.installed()
    }

    async fn retire(&self) {
        self.calls.lock_recover().push(SlotCall::Retire);
        self.live.lock_recover().take();
    }

    fn install(&self, client: Arc<ObsClient>) {
        self.calls.lock_recover().push(SlotCall::Install);
        *self.live.lock_recover() = Some(client);
    }
}

struct Harness {
    credentials: Arc<MemoryCredentials>,
    settings: Arc<MemorySettings>,
    slot: Arc<RecordingSlot>,
    setup: Arc<ObsSetup>,
}

fn harness_over(credentials: MemoryCredentials) -> Harness {
    let credentials = Arc::new(credentials);
    let settings = Arc::new(MemorySettings::new());
    let slot = Arc::new(RecordingSlot::default());
    let setup = Arc::new(ObsSetup::new(
        Arc::clone(&credentials) as Arc<dyn CredentialsRepo>,
        Arc::clone(&settings) as Arc<dyn SettingsRepo>,
        Arc::new(CapturingPublisher::default()),
        Arc::clone(&slot) as Arc<dyn ObsClientSlot>,
    ));
    Harness {
        credentials,
        settings,
        slot,
        setup,
    }
}

fn harness() -> Harness {
    harness_over(MemoryCredentials::default())
}

fn text(value: &str) -> QuickActionFieldValue {
    QuickActionFieldValue::Text(value.to_owned())
}

fn draft_with(
    values: impl IntoIterator<Item = (&'static str, QuickActionFieldValue)>,
) -> SetupDraft {
    SetupDraft {
        values: values
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
        target: None,
    }
}

fn draft_for(port: u16) -> SetupDraft {
    draft_with([
        (HOST, text(LOOPBACK)),
        (PORT, QuickActionFieldValue::Int(i64::from(port))),
        (PASSWORD, text(SAVED_PASSWORD)),
    ])
}

async fn settled(progress: SetupProgress) -> SetupStep {
    let steps = tokio::time::timeout(HANG_GUARD, progress.collect::<Vec<_>>())
        .await
        .expect("setup progress settled within the hang guard");
    steps.into_iter().last().expect("a settled step")
}

async fn saved_endpoint(credentials: &MemoryCredentials) -> Option<ObsEndpoint> {
    credentials::load(credentials)
        .await
        .expect("credential readable")
}

fn failure(message: impl Into<UserText>) -> SetupFailure {
    SetupFailure::new(message)
}

async fn refusing_port() -> u16 {
    let listener = TcpListener::bind((LOOPBACK, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            drop(stream);
        }
    });
    port
}

async fn answering_obs_port() -> u16 {
    let listener = TcpListener::bind((LOOPBACK, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve_obs(stream));
        }
    });
    port
}

async fn obs_port_answering_probe_only() -> u16 {
    let listener = TcpListener::bind((LOOPBACK, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        if let Ok((probe, _)) = listener.accept().await {
            serve_obs(probe).await;
        }
        while let Ok((stream, _)) = listener.accept().await {
            drop(stream);
        }
    });
    port
}

async fn next_frame(socket: &mut WebSocketStream<TcpStream>) -> Option<Value> {
    while let Some(Ok(message)) = socket.next().await {
        if let Message::Text(frame) = message {
            return serde_json::from_str(frame.as_str()).ok();
        }
    }
    None
}

async fn send_frame(socket: &mut WebSocketStream<TcpStream>, frame: Value) -> bool {
    socket.send(Message::text(frame.to_string())).await.is_ok()
}

fn reply_to(request_type: &str) -> (bool, u16, Value) {
    match request_type {
        "GetVersion" => (
            true,
            OBS_SUCCESS,
            json!({
                "obsVersion": "31.0.0",
                "obsWebSocketVersion": "5.5.0",
                "rpcVersion": 1,
                "availableRequests": [],
                "supportedImageFormats": [],
                "platform": "linux",
                "platformDescription": "loopback fake",
            }),
        ),
        "GetSceneList" => (
            true,
            OBS_SUCCESS,
            json!({ "scenes": [{ "sceneName": "Main", "sceneUuid": "6f1d3c1e-8a3b-4b8e-9d1a-0c2b3a4d5e6f", "sceneIndex": 0 }] }),
        ),
        _ => (false, OBS_RESOURCE_NOT_FOUND, Value::Null),
    }
}

async fn serve_obs(stream: TcpStream) {
    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    let hello = json!({ "op": HELLO_OP, "d": { "obsWebSocketVersion": "5.5.0", "rpcVersion": 1 } });
    if !send_frame(&mut socket, hello).await {
        return;
    }
    loop {
        match next_frame(&mut socket).await {
            Some(frame) if frame["op"].as_u64() == Some(IDENTIFY_OP) => break,
            Some(_) => {}
            None => return,
        }
    }
    let identified = json!({ "op": IDENTIFIED_OP, "d": { "negotiatedRpcVersion": 1 } });
    if !send_frame(&mut socket, identified).await {
        return;
    }
    while let Some(frame) = next_frame(&mut socket).await {
        if frame["op"].as_u64() != Some(REQUEST_OP) {
            continue;
        }
        let request_type = frame["d"]["requestType"].as_str().unwrap_or_default();
        let (result, code, data) = reply_to(request_type);
        let response = json!({ "op": RESPONSE_OP, "d": {
            "requestType": request_type,
            "requestId": frame["d"]["requestId"],
            "requestStatus": { "result": result, "code": code },
            "responseData": data,
        }});
        if !send_frame(&mut socket, response).await {
            return;
        }
    }
}

mod draft_endpoint {
    use super::*;

    #[rstest]
    #[case::absent(None, DEFAULT_OBS_PORT)]
    #[case::blank_text(Some(text("   ")), DEFAULT_OBS_PORT)]
    #[case::padded_text(Some(text(" 4456 ")), 4456)]
    #[case::lowest_int(Some(QuickActionFieldValue::Int(1)), 1)]
    #[case::highest_int(Some(QuickActionFieldValue::Int(65_535)), 65_535)]
    #[case::highest_text(Some(text("65535")), 65_535)]
    fn port_resolves_to_entered_or_default_value(
        #[case] port: Option<QuickActionFieldValue>,
        #[case] expected: u16,
    ) {
        let draft = draft_with(port.map(|value| (PORT, value)));

        let endpoint = endpoint_of(&draft).expect("a usable port");

        assert_eq!(endpoint.port, expected);
    }

    #[rstest]
    #[case::zero_int(QuickActionFieldValue::Int(0))]
    #[case::negative_int(QuickActionFieldValue::Int(-1))]
    #[case::one_over_highest_int(QuickActionFieldValue::Int(65_536))]
    #[case::zero_text(text("0"))]
    #[case::one_over_highest_text(text("65536"))]
    #[case::non_numeric_text(text("44a5"))]
    #[case::toggle(QuickActionFieldValue::Toggle(true))]
    fn unusable_port_fails_on_port_field(#[case] port: QuickActionFieldValue) {
        let draft = draft_with([(PORT, port)]);

        let error = endpoint_of(&draft).expect_err("an unusable port");

        assert_eq!(
            error,
            SetupFailure {
                message: SETUP_INVALID_PORT.into(),
                field: Some(PORT.to_owned()),
            }
        );
    }

    #[rstest]
    #[case::absent(None)]
    #[case::blank(Some(text("  ")))]
    fn host_falls_back_to_localhost_when_not_entered(#[case] host: Option<QuickActionFieldValue>) {
        let draft = draft_with(host.map(|value| (HOST, value)));

        let endpoint = endpoint_of(&draft).expect("a usable endpoint");

        assert_eq!(endpoint.host, DEFAULT_HOST);
    }

    #[test]
    fn password_keeps_surrounding_spaces() {
        let draft = draft_with([(PASSWORD, text(" spaced secret "))]);

        let endpoint = endpoint_of(&draft).expect("a usable endpoint");

        assert_eq!(endpoint.password(), Some(" spaced secret "));
    }
}

mod connection_failure {
    use super::*;

    #[rstest]
    #[case::connect(ObsError::Connect(String::new()), messages::setup_unreachable().into())]
    #[case::authentication(ObsError::Authentication, messages::password_rejected().into())]
    #[case::timeout(ObsError::Timeout, messages::request_timed_out().into())]
    #[case::storage(ObsError::Storage(StorageError::Decryption), SETUP_PROBLEM_STORAGE.into())]
    #[case::other(ObsError::NotConnected, messages::connect_attempt_ended().into())]
    fn reports_message_matching_its_cause(#[case] error: ObsError, #[case] expected: UserText) {
        assert_eq!(attempt_failure(&error), failure(expected));
    }
}

mod stored {
    use super::*;

    #[tokio::test]
    async fn returns_saved_endpoint_values() {
        let credentials = MemoryCredentials::default();
        credentials::store(
            &credentials,
            &ObsEndpoint::new("192.0.2.10", 4460, SAVED_PASSWORD),
        )
        .await
        .unwrap();
        let harness = harness_over(credentials);

        let stored = harness.setup.stored().await.expect("stored setup");

        assert_eq!(
            stored.values,
            BTreeMap::from([
                (HOST.to_owned(), text("192.0.2.10")),
                (PORT.to_owned(), QuickActionFieldValue::Int(4460)),
                (PASSWORD.to_owned(), text(SAVED_PASSWORD)),
            ])
        );
    }

    #[rstest]
    #[case::with_password(SAVED_PASSWORD, vec![PASSWORD.to_owned()])]
    #[case::without_password("", vec![])]
    #[tokio::test]
    async fn marks_password_stored_only_when_one_was_saved(
        #[case] password: &str,
        #[case] expected: Vec<String>,
    ) {
        let credentials = MemoryCredentials::default();
        credentials::store(&credentials, &ObsEndpoint::new(LOOPBACK, 4455, password))
            .await
            .unwrap();
        let harness = harness_over(credentials);

        let stored = harness.setup.stored().await.expect("stored setup");

        assert_eq!(
            stored.stored_secrets,
            expected.into_iter().collect::<BTreeSet<_>>()
        );
    }

    #[rstest]
    #[case::nothing_saved(MemoryCredentials::default())]
    #[case::unreadable_credential(MemoryCredentials::holding("obs:default", "{not json"))]
    #[tokio::test]
    async fn offers_default_endpoint_when_no_usable_credential(
        #[case] credentials: MemoryCredentials,
    ) {
        let harness = harness_over(credentials);

        let stored = harness.setup.stored().await.expect("stored setup");

        assert_eq!(
            stored.values,
            BTreeMap::from([
                (HOST.to_owned(), text(DEFAULT_HOST)),
                (
                    PORT.to_owned(),
                    QuickActionFieldValue::Int(i64::from(DEFAULT_OBS_PORT))
                ),
                (PASSWORD.to_owned(), text("")),
            ])
        );
    }

    #[tokio::test]
    async fn live_values_carry_saved_flags() {
        let harness = harness();
        harness.settings.seed(&OBS_AUTO_RECONNECT, &false).unwrap();
        harness
            .settings
            .seed(&OBS_CONNECT_ON_LAUNCH, &true)
            .unwrap();

        let stored = harness.setup.stored().await.expect("stored setup");

        assert_eq!(
            stored.live_values,
            BTreeMap::from([
                (
                    OBS_AUTO_RECONNECT.name().to_owned(),
                    QuickActionFieldValue::Toggle(false)
                ),
                (
                    OBS_CONNECT_ON_LAUNCH.name().to_owned(),
                    QuickActionFieldValue::Toggle(true)
                ),
            ])
        );
    }
}

mod adjust {
    use super::*;

    #[rstest]
    #[case::auto_reconnect(OBS_AUTO_RECONNECT)]
    #[case::connect_on_launch(OBS_CONNECT_ON_LAUNCH)]
    #[tokio::test]
    async fn toggle_persists_flag(#[case] setting: Setting<Flag>) {
        let harness = harness();

        harness
            .setup
            .adjust(setting.name(), QuickActionFieldValue::Toggle(false))
            .await
            .expect("flag stored");

        assert!(!read_setting_or_default(&*harness.settings, &setting).await);
    }

    #[tokio::test]
    async fn auto_reconnect_toggle_reaches_live_client() {
        let harness = harness();
        let endpoint = ObsEndpoint::new(LOOPBACK, refusing_port().await, "");
        let client = ObsClient::connect(
            ObsConnectConfig {
                endpoint,
                timing: ObsTiming::default(),
            },
            Arc::new(CapturingPublisher::default()),
        )
        .await
        .unwrap();
        harness.slot.install(Arc::new(client));

        harness
            .setup
            .adjust(
                OBS_AUTO_RECONNECT.name(),
                QuickActionFieldValue::Toggle(false),
            )
            .await
            .expect("flag stored");

        let live = harness.slot.installed().expect("live client");
        settle_until("refused client parks disconnected", || {
            live.connection_state() == ConnectionState::Disconnected
        })
        .await;
    }

    #[rstest]
    #[case::unknown_key("obs.unknown", QuickActionFieldValue::Toggle(true))]
    #[case::non_toggle_value(OBS_AUTO_RECONNECT.name(), text("true"))]
    #[tokio::test]
    async fn rejects_anything_but_known_flag_toggle(
        #[case] key: &str,
        #[case] value: QuickActionFieldValue,
    ) {
        let harness = harness();

        let error = harness
            .setup
            .adjust(key, value)
            .await
            .expect_err("rejected");

        assert_eq!(error, failure(SETUP_PROBLEM_LOCAL));
    }

    #[tokio::test]
    async fn reports_storage_problem_when_flag_write_fails() {
        let harness = harness();
        harness.settings.fail_writes(true);

        let error = harness
            .setup
            .adjust(
                OBS_CONNECT_ON_LAUNCH.name(),
                QuickActionFieldValue::Toggle(false),
            )
            .await
            .expect_err("write refused");

        assert_eq!(error, failure(SETUP_PROBLEM_STORAGE));
    }
}

mod probe {
    use super::*;

    #[tokio::test]
    async fn succeeds_with_one_detail_line_when_obs_answers() {
        let harness = harness();
        let port = answering_obs_port().await;

        let step = settled(Arc::clone(&harness.setup).probe(draft_for(port))).await;

        let SetupStep::Succeeded(success) = step else {
            panic!("expected a successful probe, got {step:?}");
        };
        assert!(matches!(
            success.lines.as_slice(),
            [UserText::Message(line)] if *line.code() == messages_probe_detail_code()
        ));
    }

    #[tokio::test]
    async fn leaves_credentials_unsaved_when_obs_answers() {
        let harness = harness();
        let port = answering_obs_port().await;

        settled(Arc::clone(&harness.setup).probe(draft_for(port))).await;

        assert!(saved_endpoint(&harness.credentials).await.is_none());
    }

    #[tokio::test]
    async fn fails_as_unreachable_when_nothing_answers() {
        let harness = harness();
        let port = refusing_port().await;

        let step = settled(Arc::clone(&harness.setup).probe(draft_for(port))).await;

        assert_eq!(
            step,
            SetupStep::Failed(failure(messages::setup_unreachable()))
        );
    }

    fn messages_probe_detail_code() -> MessageCode {
        messages::setup_probe_detail("", 0, 0).code().clone()
    }
}

mod commit {
    use super::*;

    #[tokio::test]
    async fn saves_entered_endpoint_when_obs_answers() {
        let harness = harness();
        let port = answering_obs_port().await;

        let step = settled(Arc::clone(&harness.setup).commit(draft_for(port))).await;
        assert!(matches!(step, SetupStep::Succeeded(_)), "{step:?}");

        let saved = saved_endpoint(&harness.credentials)
            .await
            .expect("saved endpoint");
        assert_eq!(
            (saved.url(), saved.password()),
            (format!("ws://{LOOPBACK}:{port}"), Some(SAVED_PASSWORD))
        );
    }

    #[tokio::test]
    async fn retires_live_client_before_installing_new_one() {
        let harness = harness();
        let port = answering_obs_port().await;

        settled(Arc::clone(&harness.setup).commit(draft_for(port))).await;

        assert_eq!(
            harness.slot.calls(),
            vec![SlotCall::Retire, SlotCall::Install]
        );
    }

    #[tokio::test]
    async fn installs_new_client_when_saved_credential_cannot_be_read_back() {
        let harness = harness();
        harness.credentials.refuse_next_read();
        let port = answering_obs_port().await;

        settled(Arc::clone(&harness.setup).commit(draft_for(port))).await;

        assert_eq!(
            harness.slot.calls(),
            vec![SlotCall::Retire, SlotCall::Install]
        );
    }

    #[tokio::test]
    async fn new_client_follows_saved_auto_reconnect_flag() {
        let harness = harness();
        harness.settings.seed(&OBS_AUTO_RECONNECT, &false).unwrap();
        let port = obs_port_answering_probe_only().await;

        settled(Arc::clone(&harness.setup).commit(draft_for(port))).await;

        let installed = harness.slot.installed().expect("installed client");
        settle_until("refused client parks disconnected", || {
            installed.connection_state() == ConnectionState::Disconnected
        })
        .await;
    }

    #[tokio::test]
    async fn keeps_saved_endpoint_when_obs_unreachable() {
        let credentials = MemoryCredentials::default();
        credentials::store(
            &credentials,
            &ObsEndpoint::new("192.0.2.10", 4460, SAVED_PASSWORD),
        )
        .await
        .unwrap();
        let harness = harness_over(credentials);
        let port = refusing_port().await;

        settled(Arc::clone(&harness.setup).commit(draft_for(port))).await;

        let saved = saved_endpoint(&harness.credentials)
            .await
            .expect("saved endpoint");
        assert_eq!(saved.url(), "ws://192.0.2.10:4460");
    }

    #[tokio::test]
    async fn keeps_live_client_when_obs_unreachable() {
        let harness = harness();
        let port = refusing_port().await;

        settled(Arc::clone(&harness.setup).commit(draft_for(port))).await;

        assert!(harness.slot.calls().is_empty());
    }

    #[tokio::test]
    async fn keeps_live_client_when_credential_write_fails() {
        let harness = harness();
        harness.credentials.refuse_every_write(true);
        let port = answering_obs_port().await;

        let step = settled(Arc::clone(&harness.setup).commit(draft_for(port))).await;

        assert_eq!(
            (step, harness.slot.calls()),
            (SetupStep::Failed(failure(SETUP_PROBLEM_STORAGE)), vec![])
        );
    }
}

mod forget {
    use super::*;

    async fn saved_setup() -> Harness {
        let credentials = MemoryCredentials::default();
        credentials::store(
            &credentials,
            &ObsEndpoint::new("192.0.2.10", 4460, SAVED_PASSWORD),
        )
        .await
        .unwrap();
        harness_over(credentials)
    }

    #[tokio::test]
    async fn removes_saved_password_keeping_address() {
        let harness = saved_setup().await;

        harness.setup.forget().await.expect("password removed");

        let saved = saved_endpoint(&harness.credentials)
            .await
            .expect("saved endpoint");
        assert_eq!(
            (saved.url(), saved.password()),
            ("ws://192.0.2.10:4460".to_owned(), None)
        );
    }

    #[tokio::test]
    async fn retires_live_client() {
        let harness = saved_setup().await;

        harness.setup.forget().await.expect("password removed");

        assert_eq!(harness.slot.calls(), vec![SlotCall::Retire]);
    }

    #[tokio::test]
    async fn keeps_live_client_when_credential_write_fails() {
        let harness = saved_setup().await;
        harness.credentials.refuse_every_write(true);

        let outcome = harness.setup.forget().await;

        assert_eq!(
            (outcome, harness.slot.calls()),
            (Err(failure(SETUP_PROBLEM_STORAGE)), vec![])
        );
    }
}
