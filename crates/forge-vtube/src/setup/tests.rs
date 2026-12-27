use std::sync::Mutex;

use forge_storage::test_support::MemorySettings;
use forge_test_support::HANG_GUARD;
use forge_types::{MessageArg, RecoverMutex};
use rstest::rstest;
use tokio::net::TcpListener;

use super::*;
use crate::client::tests::{
    CapturingPublisher, FakeVts, MemoryCredentials, PeerConn, SETTLE, stored_token_creds,
};
use crate::vocabulary::VTubeDisconnectReason;

const LOOPBACK: &str = "127.0.0.1";
const VTS_VERSION: &str = "1.30.1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotCall {
    Retire,
    Install,
}

#[derive(Default)]
struct RecordingSlot {
    live: Mutex<Option<Arc<VTubeClient>>>,
    calls: Mutex<Vec<SlotCall>>,
    credentials: Arc<MemoryCredentials>,
    bundle_at_retire: Mutex<Option<String>>,
}

impl RecordingSlot {
    fn calls(&self) -> Vec<SlotCall> {
        self.calls.lock_recover().clone()
    }

    fn installed(&self) -> Option<Arc<VTubeClient>> {
        self.live.lock_recover().clone()
    }
}

#[async_trait]
impl VTubeClientSlot for RecordingSlot {
    fn live(&self) -> Option<Arc<VTubeClient>> {
        self.installed()
    }

    async fn retire(&self) {
        self.calls.lock_recover().push(SlotCall::Retire);
        *self.bundle_at_retire.lock_recover() = self.credentials.stored(crate::VTUBE_CREDENTIAL_ID);
        self.live.lock_recover().take();
    }

    fn install(&self, client: Arc<VTubeClient>) {
        self.calls.lock_recover().push(SlotCall::Install);
        *self.live.lock_recover() = Some(client);
    }
}

struct Harness {
    settings: Arc<MemorySettings>,
    slot: Arc<RecordingSlot>,
    setup: Arc<VTubeSetup>,
}

fn harness_over(credentials: Arc<MemoryCredentials>) -> Harness {
    let settings = Arc::new(MemorySettings::new());
    let slot = Arc::new(RecordingSlot {
        credentials: Arc::clone(&credentials),
        ..RecordingSlot::default()
    });
    let setup = Arc::new(VTubeSetup::new(
        credentials as Arc<dyn CredentialsRepo>,
        Arc::clone(&settings) as Arc<dyn SettingsRepo>,
        CapturingPublisher::shared(),
        Arc::clone(&slot) as Arc<dyn VTubeClientSlot>,
    ));
    Harness {
        settings,
        slot,
        setup,
    }
}

fn harness() -> Harness {
    harness_over(Arc::new(MemoryCredentials::default()))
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

fn draft_for_port(port: u16) -> SetupDraft {
    draft_with([
        (HOST, text(LOOPBACK)),
        (PORT, QuickActionFieldValue::Int(i64::from(port))),
    ])
}

fn draft_for(vts: &FakeVts) -> SetupDraft {
    let port = vts
        .endpoint
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .expect("fake VTube Studio endpoint carries a port");
    draft_for_port(port)
}

async fn refused_port() -> u16 {
    let listener = TcpListener::bind((LOOPBACK, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    port
}

async fn next_step(progress: &mut SetupProgress) -> Option<SetupStep> {
    tokio::time::timeout(HANG_GUARD, progress.next())
        .await
        .expect("setup progress moved within the hang guard")
}

async fn all_steps(progress: SetupProgress) -> Vec<SetupStep> {
    tokio::time::timeout(HANG_GUARD, progress.collect::<Vec<_>>())
        .await
        .expect("setup progress settled within the hang guard")
}

async fn settled(progress: SetupProgress) -> SetupStep {
    all_steps(progress)
        .await
        .into_iter()
        .last()
        .expect("a settled step")
}

async fn connected_commit(harness: &Harness) -> (SetupStep, PeerConn) {
    let mut vts = FakeVts::bind().await;
    let progress = Arc::clone(&harness.setup).commit(draft_for(&vts));
    tokio::join!(settled(progress), vts.logged_in_conn())
}

async fn reach_approval_prompt(progress: &mut SetupProgress) {
    loop {
        match next_step(progress).await {
            Some(step) if step == awaiting_approval() => return,
            Some(SetupStep::Busy) => {}
            other => panic!("expected the approval prompt, got {other:?}"),
        }
    }
}

fn awaiting_approval() -> SetupStep {
    SetupStep::AwaitingOutside {
        prompt: SETUP_AWAITING_APPROVAL.into(),
    }
}

fn field_failure(message: MessageCode, field: &str) -> SetupFailure {
    SetupFailure {
        message: message.into(),
        field: Some(field.to_owned()),
    }
}

mod draft_endpoint {
    use super::*;

    #[rstest]
    #[case::absent(None, DEFAULT_VTS_PORT)]
    #[case::blank_text(Some(text("   ")), DEFAULT_VTS_PORT)]
    #[case::padded_text(Some(text(" 8002 ")), 8002)]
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
    #[case::non_numeric_text(text("80a1"))]
    #[case::toggle(QuickActionFieldValue::Toggle(true))]
    fn unusable_port_fails_on_port_field(#[case] port: QuickActionFieldValue) {
        let draft = draft_with([(PORT, port)]);

        let error = endpoint_of(&draft).err();

        assert_eq!(error, Some(field_failure(SETUP_INVALID_PORT, PORT)));
    }

    #[rstest]
    #[case::absent(None)]
    #[case::blank(Some(text("  ")))]
    fn host_falls_back_to_localhost_when_not_entered(#[case] host: Option<QuickActionFieldValue>) {
        let draft = draft_with(host.map(|value| (HOST, value)));

        let endpoint = endpoint_of(&draft).expect("a usable endpoint");

        assert_eq!(endpoint.host, DEFAULT_HOST);
    }

    #[rstest]
    #[case::name("studio.lan")]
    #[case::padded_name(" studio.lan ")]
    #[case::ipv4("192.0.2.10")]
    #[case::bracketed_ipv6("[::1]")]
    #[case::bracketed_ipv6_with_zone("[fe80::1%eth0]")]
    fn usable_host_is_dialed_as_entered(#[case] host: &str) {
        let draft = draft_with([(HOST, text(host))]);

        let endpoint = endpoint_of(&draft).expect("a usable host");

        assert_eq!(endpoint.host, host.trim());
    }

    #[rstest]
    #[case::bare_ipv6("::1")]
    #[case::host_with_port("studio.lan:8001")]
    #[case::url("ws://studio.lan")]
    #[case::path("studio.lan/path")]
    #[case::backslash("studio.lan\\path")]
    #[case::query("studio.lan?query")]
    #[case::fragment("studio.lan#frag")]
    #[case::user_info("user@studio.lan")]
    #[case::inner_space("studio lan")]
    #[case::inner_tab("studio\tlan")]
    fn unusable_host_fails_on_host_field(#[case] host: &str) {
        let draft = draft_with([(HOST, text(host))]);

        let error = endpoint_of(&draft).err();

        assert_eq!(error, Some(field_failure(SETUP_INVALID_HOST, HOST)));
    }
}

mod stored {
    use super::*;

    #[tokio::test]
    async fn returns_saved_endpoint_values() {
        let credentials = Arc::new(MemoryCredentials::default());
        credentials::store(&*credentials, "saved-token", "192.0.2.10", 8010, false)
            .await
            .unwrap();
        let harness = harness_over(credentials);

        let stored = harness.setup.stored().await.expect("stored setup");

        assert_eq!(
            stored.values,
            BTreeMap::from([
                (HOST.to_owned(), text("192.0.2.10")),
                (PORT.to_owned(), QuickActionFieldValue::Int(8010)),
            ])
        );
    }

    #[rstest]
    #[case::nothing_saved(MemoryCredentials::default())]
    #[case::unreadable_credential(MemoryCredentials::holding(
        crate::VTUBE_CREDENTIAL_ID,
        "{not json"
    ))]
    #[tokio::test]
    async fn offers_default_endpoint_when_no_usable_credential(
        #[case] credentials: MemoryCredentials,
    ) {
        let harness = harness_over(Arc::new(credentials));

        let stored = harness.setup.stored().await.expect("stored setup");

        assert_eq!(
            stored.values,
            BTreeMap::from([
                (HOST.to_owned(), text(DEFAULT_HOST)),
                (
                    PORT.to_owned(),
                    QuickActionFieldValue::Int(i64::from(DEFAULT_VTS_PORT))
                ),
            ])
        );
    }

    #[rstest]
    #[case::saved_token("saved-token", vec![TOKEN.to_owned()])]
    #[case::removed_token("", vec![])]
    #[tokio::test]
    async fn marks_token_stored_only_while_one_is_saved(
        #[case] token: &str,
        #[case] expected: Vec<String>,
    ) {
        let credentials = Arc::new(MemoryCredentials::default());
        credentials::store(&*credentials, token, LOOPBACK, 8001, false)
            .await
            .unwrap();
        let harness = harness_over(credentials);

        let stored = harness.setup.stored().await.expect("stored setup");

        assert_eq!(
            stored.stored_secrets.into_iter().collect::<Vec<_>>(),
            expected
        );
    }

    #[tokio::test]
    async fn live_values_carry_saved_flags() {
        let harness = harness();
        harness
            .settings
            .seed(&VTUBE_AUTO_RECONNECT, &false)
            .unwrap();
        harness
            .settings
            .seed(&VTUBE_CONNECT_ON_LAUNCH, &true)
            .unwrap();

        let stored = harness.setup.stored().await.expect("stored setup");

        assert_eq!(
            stored.live_values,
            BTreeMap::from([
                (
                    VTUBE_AUTO_RECONNECT.name().to_owned(),
                    QuickActionFieldValue::Toggle(false)
                ),
                (
                    VTUBE_CONNECT_ON_LAUNCH.name().to_owned(),
                    QuickActionFieldValue::Toggle(true)
                ),
            ])
        );
    }
}

mod forget {
    use super::*;

    const SAVED_TOKEN: &str = "vts-setup-token-5e1d";

    async fn saved_credentials() -> Arc<MemoryCredentials> {
        let credentials = Arc::new(MemoryCredentials::default());
        credentials::store(&*credentials, SAVED_TOKEN, "192.0.2.10", 8010, false)
            .await
            .unwrap();
        credentials
    }

    #[tokio::test]
    async fn retires_live_client_before_removing_token() {
        let credentials = saved_credentials().await;
        let before = credentials.stored(crate::VTUBE_CREDENTIAL_ID);
        let harness = harness_over(credentials);

        harness.setup.forget().await.expect("token removed");

        assert_eq!(*harness.slot.bundle_at_retire.lock_recover(), before);
    }

    #[tokio::test]
    async fn leaves_no_token_marked_stored() {
        let harness = harness_over(saved_credentials().await);

        harness.setup.forget().await.expect("token removed");

        let stored = harness.setup.stored().await.expect("stored setup");
        assert!(stored.stored_secrets.is_empty());
    }

    #[tokio::test]
    async fn reports_storage_problem_when_credential_write_fails() {
        let credentials = saved_credentials().await;
        credentials.refuse_every_write(true);
        let harness = harness_over(credentials);

        let outcome = harness.setup.forget().await;

        assert_eq!(outcome, Err(SetupFailure::new(SETUP_PROBLEM_STORAGE)));
    }
}

mod adjust {
    use super::*;

    #[rstest]
    #[case::auto_reconnect(VTUBE_AUTO_RECONNECT)]
    #[case::connect_on_launch(VTUBE_CONNECT_ON_LAUNCH)]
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
        harness
            .slot
            .install(Arc::new(VTubeClient::new_for_test("ws://forge.invalid")));

        harness
            .setup
            .adjust(
                VTUBE_AUTO_RECONNECT.name(),
                QuickActionFieldValue::Toggle(false),
            )
            .await
            .expect("flag stored");

        let live = harness.slot.installed().expect("live client");
        assert!(!live.auto_reconnect_enabled());
    }

    #[rstest]
    #[case::unknown_key("vtube.unknown", QuickActionFieldValue::Toggle(true))]
    #[case::non_toggle_value(VTUBE_AUTO_RECONNECT.name(), text("true"))]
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

        assert_eq!(error, SetupFailure::new(SETUP_PROBLEM_LOCAL));
    }

    #[tokio::test]
    async fn reports_storage_problem_when_flag_write_fails() {
        let harness = harness();
        harness.settings.fail_writes(true);

        let error = harness
            .setup
            .adjust(
                VTUBE_CONNECT_ON_LAUNCH.name(),
                QuickActionFieldValue::Toggle(false),
            )
            .await
            .expect_err("write refused");

        assert_eq!(error, SetupFailure::new(SETUP_PROBLEM_STORAGE));
    }
}

mod probe {
    use super::*;

    async fn answer_state_request(vts: &mut FakeVts, authenticated: bool) -> PeerConn {
        let mut conn = vts
            .next_conn(SETTLE)
            .await
            .expect("forge never dialed the fake VTube Studio");
        let request = conn.expect("APIStateRequest", SETTLE).await;
        conn.tx.reply(
            &request,
            serde_json::json!({
                "active": true,
                "vTubeStudioVersion": VTS_VERSION,
                "currentSessionAuthenticated": authenticated,
            }),
        );
        conn
    }

    async fn probe_answered(authenticated: bool) -> SetupSuccess {
        let harness = harness();
        let mut vts = FakeVts::bind().await;
        let progress = Arc::clone(&harness.setup).probe(draft_for(&vts));

        let (step, _conn) = tokio::join!(
            settled(progress),
            answer_state_request(&mut vts, authenticated)
        );

        match step {
            SetupStep::Succeeded(success) => success,
            other => panic!("expected a successful probe, got {other:?}"),
        }
    }

    #[rstest]
    #[case::session_authorized(true, SETUP_PROBE_AUTHORIZED)]
    #[case::approval_needed(false, SETUP_PROBE_APPROVAL_NEEDED)]
    #[tokio::test]
    async fn last_line_reports_authorization_state(
        #[case] authenticated: bool,
        #[case] expected: MessageCode,
    ) {
        let success = probe_answered(authenticated).await;

        assert_eq!(success.lines.last(), Some(&UserText::from(expected)));
    }

    #[tokio::test]
    async fn first_line_names_vtube_studio_version() {
        let success = probe_answered(true).await;

        let Some(UserText::Message(line)) = success.lines.first() else {
            panic!("expected a message line, got {:?}", success.lines);
        };
        assert!(line.args().any(|(name, value)| {
            name == "version"
                && matches!(value, MessageArg::Verbatim(version) if version.as_str() == VTS_VERSION)
        }));
    }

    #[tokio::test]
    async fn fails_as_refused_when_nothing_listens() {
        let harness = harness();
        let port = refused_port().await;

        let step = settled(Arc::clone(&harness.setup).probe(draft_for_port(port))).await;

        assert!(
            matches!(
                &step,
                SetupStep::Failed(SetupFailure { message: UserText::Message(message), field: None })
                    if message.code().name() == "connect_refused"
            ),
            "{step:?}"
        );
    }
}

mod commit {
    use super::*;

    #[tokio::test]
    async fn rejected_draft_settles_failed_on_its_field() {
        let harness = harness();

        let steps =
            all_steps(Arc::clone(&harness.setup).commit(draft_with([(HOST, text("::1"))]))).await;

        assert_eq!(
            steps,
            vec![
                SetupStep::Busy,
                SetupStep::Failed(field_failure(SETUP_INVALID_HOST, HOST)),
            ]
        );
    }

    #[tokio::test]
    async fn rejected_draft_leaves_live_client_alone() {
        let harness = harness();

        all_steps(Arc::clone(&harness.setup).commit(draft_with([(PORT, text("0"))]))).await;

        assert!(harness.slot.calls().is_empty());
    }

    #[tokio::test]
    async fn awaits_approval_when_vtube_studio_asks_for_token() {
        let harness = harness();
        let vts = FakeVts::bind().await;
        let mut progress = Arc::clone(&harness.setup).commit(draft_for(&vts));

        let steps = [
            next_step(&mut progress).await,
            next_step(&mut progress).await,
        ];

        assert_eq!(steps, [Some(SetupStep::Busy), Some(awaiting_approval())]);
    }

    #[tokio::test]
    async fn succeeds_once_approval_is_granted() {
        let harness = harness();
        let mut vts = FakeVts::bind().await;
        let mut progress = Arc::clone(&harness.setup).commit(draft_for(&vts));
        reach_approval_prompt(&mut progress).await;
        let mut conn = vts
            .next_conn(SETTLE)
            .await
            .expect("forge never dialed the fake VTube Studio");

        let (step, ()) = tokio::join!(settled(progress), conn.accept_cold_start());

        assert_eq!(step, SetupStep::Succeeded(SetupSuccess::default()));
    }

    #[tokio::test]
    async fn succeeds_when_stored_token_is_accepted() {
        let harness = harness_over(stored_token_creds());

        let (step, _conn) = connected_commit(&harness).await;

        assert_eq!(step, SetupStep::Succeeded(SetupSuccess::default()));
    }

    #[tokio::test]
    async fn retires_live_client_before_installing_new_one() {
        let harness = harness_over(stored_token_creds());

        let (_step, _conn) = connected_commit(&harness).await;

        assert_eq!(
            harness.slot.calls(),
            vec![SlotCall::Retire, SlotCall::Install]
        );
    }

    #[rstest]
    #[case::saved_on(true)]
    #[case::saved_off(false)]
    #[tokio::test]
    async fn installed_client_follows_saved_auto_reconnect_flag(#[case] saved: bool) {
        let harness = harness_over(stored_token_creds());
        harness
            .settings
            .seed(&VTUBE_AUTO_RECONNECT, &saved)
            .unwrap();

        let (_step, _conn) = connected_commit(&harness).await;

        let installed = harness.slot.installed().expect("installed client");
        assert_eq!(installed.auto_reconnect_enabled(), saved);
    }

    #[tokio::test]
    async fn fails_with_connect_failure_when_nothing_listens() {
        let harness = harness();
        let port = refused_port().await;

        let step = settled(Arc::clone(&harness.setup).commit(draft_for_port(port))).await;

        let expected = messages::for_disconnect_reason(VTubeDisconnectReason::ConnectFailed)
            .expect("connect failure has a message");
        assert_eq!(step, SetupStep::Failed(SetupFailure::new(expected)));
    }

    #[tokio::test]
    async fn installs_nothing_when_attempt_fails() {
        let harness = harness();
        let port = refused_port().await;

        settled(Arc::clone(&harness.setup).commit(draft_for_port(port))).await;

        assert_eq!(harness.slot.calls(), vec![SlotCall::Retire]);
    }

    #[tokio::test]
    async fn dropping_progress_while_awaiting_approval_closes_attempt_socket() {
        let harness = harness();
        let mut vts = FakeVts::bind().await;
        let mut progress = Arc::clone(&harness.setup).commit(draft_for(&vts));
        reach_approval_prompt(&mut progress).await;
        let mut conn = vts
            .next_conn(SETTLE)
            .await
            .expect("forge never dialed the fake VTube Studio");

        drop(progress);

        assert!(conn.socket_ended().await);
    }
}
