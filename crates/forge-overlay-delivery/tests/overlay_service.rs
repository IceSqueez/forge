#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use crate::support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_overlay::{
    AudioAnnouncement, CONFIG_FILE, ChatAvatarSlot, GENERATOR_VERSION, MARKUP_FILE, OverlayError,
    RESERVED_DIRECTORY, RowAvatar, RowRemoval, RowRemovalScope, STYLE_FILE, SampleContext,
    announcement_content, effective_overlay_config,
};
use forge_overlay_delivery::{
    MaterializePass, OVERLAY_TEST_FIRE_KIND, OverlayConnectFanout, OverlayConnectListener,
    OverlayDefinitionChanges, OverlayDelivery, OverlayDeliveryError, OverlayDispatch,
    OverlayFrameSink, OverlayPage, OverlayReceivers, OverlaySampleSource, OverlaySendOptions,
    OverlayServiceHandle, OverlayServiceParts, TestFire,
};
use forge_platform_core::{AvatarLookup, ViewerAvatarSource};
use forge_storage::settings::core_settings;
use forge_storage::test_support::MemorySettings;
use forge_storage::{
    MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo,
    StorageError,
};
use forge_types::{ArgStack, OverlayCredential, PlatformId, Variant};
use rstest::rstest;
use tempfile::TempDir;
use time::OffsetDateTime;

const ALERT_KIND: &str = "overlay.alert";
const BLANK_KIND: &str = "overlay.blank";
const CHAT_KIND: &str = "overlay.chat";
const GOAL_KIND: &str = "overlay.goal";
const UNSHIPPED_KIND: &str = "overlay.vendor_unshipped";
const STAGE: &str = "stage-alert";

const LABEL_KEY: &str = "label";
const VALUE_KEY: &str = "value";
const TARGET_KEY: &str = "target";
const TEXT_COLOR_KEY: &str = "text_color";
const HEADLINE_KEY: &str = "headline";
const SUBLINE_KEY: &str = "subline";
const POSITION_KEY: &str = "position";

const SAMPLE_HEADLINE: &str = "Thanks for the raid";
const SAMPLE_SUBLINE: &str = "200 viewers arrived";

#[derive(Debug, Clone, Copy)]
enum Lifecycle {
    Delete,
    Disable,
}

impl Lifecycle {
    async fn apply(self, service: &OverlayServiceHandle, id: &OverlayId) -> bool {
        match self {
            Self::Delete => service.delete(id).await,
            Self::Disable => service.set_enabled(id, false).await,
        }
        .expect("the store answers the change")
    }
}

#[derive(Default)]
struct CountingPage {
    frames: Mutex<usize>,
}

#[async_trait]
impl OverlayFrameSink for CountingPage {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        _: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        *self.frames.lock().unwrap() += 1;
        OverlayReceivers {
            sources: 1,
            preview_tabs: 0,
        }
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

struct NoPages;

#[async_trait]
impl OverlayFrameSink for NoPages {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        _: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        OverlayReceivers::default()
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

fn parts(repo: Arc<dyn OverlayRepo>, frames: Arc<dyn OverlayFrameSink>) -> OverlayServiceParts {
    OverlayServiceParts {
        default_root: PathBuf::new(),
        date_names: forge_bus::DateNamesHandle::default(),
        tasks: forge_net::TaskOwner::new(),
        repo,
        settings: Arc::new(MemorySettings::new()) as Arc<dyn SettingsRepo>,
        kinds: support::builtin_kinds(),
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        frames,
        media: None,
        speaker: None,
        latest: None,
    }
}

fn service(repo: MockOverlayRepo, page: Arc<CountingPage>) -> OverlayServiceHandle {
    OverlayServiceHandle::new(parts(Arc::new(repo), page))
}

struct NeutralSamples;

#[async_trait]
impl OverlaySampleSource for NeutralSamples {
    async fn sample(&self, _: &OverlayId) -> SampleContext {
        SampleContext::neutral()
    }
}

fn sample_of(definition: &OverlayDefinition) -> OverlayConfig {
    let kinds = support::builtin_kinds();
    let descriptor = kinds
        .get(&definition.kind_id)
        .unwrap_or_else(|| panic!("the kind {} does not ship", definition.kind_id));
    effective_overlay_config(descriptor, &definition.config)
}

#[derive(Debug, Clone, PartialEq)]
struct ContentFrame {
    identity: OverlayId,
    content: serde_json::Value,
    duration_ms: Option<u64>,
}

#[derive(Default)]
struct RecordingSink {
    frames: Mutex<Vec<ContentFrame>>,
    reloads: Mutex<Vec<OverlayId>>,
    revoked: Mutex<Vec<OverlayId>>,
    removals: Mutex<Vec<(OverlayId, RowRemoval)>>,
    avatars: Mutex<Vec<(OverlayId, RowAvatar)>>,
}

impl RecordingSink {
    fn avatars(&self) -> Vec<(OverlayId, RowAvatar)> {
        self.avatars.lock().unwrap().clone()
    }

    fn removals(&self) -> Vec<(OverlayId, RowRemoval)> {
        self.removals.lock().unwrap().clone()
    }

    fn frames(&self) -> Vec<ContentFrame> {
        self.frames.lock().unwrap().clone()
    }

    fn reloads(&self) -> Vec<OverlayId> {
        self.reloads.lock().unwrap().clone()
    }

    fn revoked(&self) -> Vec<OverlayId> {
        self.revoked.lock().unwrap().clone()
    }
}

#[async_trait]
impl OverlayFrameSink for RecordingSink {
    async fn deliver_content(
        &self,
        identity: &OverlayId,
        content: serde_json::Value,
        duration_ms: Option<u64>,
    ) -> OverlayReceivers {
        self.frames.lock().unwrap().push(ContentFrame {
            identity: identity.clone(),
            content,
            duration_ms,
        });
        OverlayReceivers {
            sources: 1,
            preview_tabs: 0,
        }
    }

    async fn deliver_content_to_page(
        &self,
        identity: &OverlayId,
        _: OverlayPage,
        content: serde_json::Value,
    ) -> OverlayReceivers {
        self.deliver_content(identity, content, None).await
    }

    async fn deliver_reload(&self, identity: &OverlayId) {
        self.reloads.lock().unwrap().push(identity.clone());
    }

    async fn revoke(&self, identity: &OverlayId) {
        self.revoked.lock().unwrap().push(identity.clone());
    }

    async fn deliver_removal(&self, identity: &OverlayId, removal: &RowRemoval) {
        self.removals
            .lock()
            .unwrap()
            .push((identity.clone(), removal.clone()));
    }

    async fn deliver_avatar(&self, identity: &OverlayId, avatar: &RowAvatar) {
        self.avatars
            .lock()
            .unwrap()
            .push((identity.clone(), avatar.clone()));
    }
}

fn definition(id: &str) -> OverlayDefinition {
    definition_of_kind(id, ALERT_KIND)
}

fn definition_of_kind(id: &str, kind_id: &str) -> OverlayDefinition {
    support::overlay_definition(id, kind_id, OverlayConfig::new())
}

fn current_schema(kind_id: &str) -> u32 {
    support::builtin_kinds()
        .get(kind_id)
        .expect("a builtin overlay kind")
        .config_schema_version()
}

fn text_config(pairs: &[(&str, &str)]) -> OverlayConfig {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), Variant::String((*value).to_owned())))
        .collect()
}

type RetainedStore = Arc<Mutex<Vec<(OverlayId, OverlayConfig)>>>;

struct Harness {
    _home: TempDir,
    root: PathBuf,
    bus: Arc<EventBus>,
    sink: Arc<RecordingSink>,
    saved: Arc<Mutex<Vec<OverlayDefinition>>>,
    retained: RetainedStore,
    service: OverlayServiceHandle,
}

impl Harness {
    fn saved(&self) -> Vec<OverlayDefinition> {
        self.saved.lock().unwrap().clone()
    }

    fn retained_for(&self, id: &OverlayId) -> Option<OverlayConfig> {
        self.retained
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(stored, _)| stored == id)
            .map(|(_, content)| content.clone())
    }

    fn directory_of(&self, id: &OverlayId) -> PathBuf {
        self.root.canonicalize().unwrap().join(id.as_str())
    }

    async fn send(
        &self,
        id: &OverlayId,
        content: &OverlayConfig,
        args: &ArgStack,
    ) -> OverlayDispatch {
        self.service
            .send_to(id, content, args, OverlaySendOptions::default())
            .await
            .expect("a stored overlay of a shipped look accepts a send")
    }

    async fn materialize_all(&self) -> MaterializePass {
        self.service
            .materialize_all(&NeutralSamples)
            .await
            .expect("the pass runs")
    }
}

fn harness(definitions: Vec<OverlayDefinition>, attach_sink: bool) -> Harness {
    let home = TempDir::new().unwrap();
    let root = home.path().join("overlays");
    let saved: Arc<Mutex<Vec<OverlayDefinition>>> = Arc::new(Mutex::new(Vec::new()));

    let mut repo = MockOverlayRepo::new();
    let listed = definitions.clone();
    repo.expect_list().returning(move || Ok(listed.clone()));
    let stored = definitions;
    repo.expect_get()
        .returning(move |id| Ok(stored.iter().find(|d| &d.id == id).cloned()));
    let captured = Arc::clone(&saved);
    repo.expect_save().returning(move |definition| {
        captured.lock().unwrap().push(definition.clone());
        Ok(())
    });
    repo.expect_set_enabled().returning(|_, _| Ok(true));

    let retained: RetainedStore = Arc::new(Mutex::new(Vec::new()));
    let writes = Arc::clone(&retained);
    repo.expect_set_retained_content()
        .returning(move |id, content| {
            writes.lock().unwrap().push((id.clone(), content.clone()));
            Ok(())
        });
    let reads = Arc::clone(&retained);
    repo.expect_get_retained_content().returning(move |id| {
        Ok(reads
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(stored, _)| stored == id)
            .map(|(_, content)| content.clone()))
    });

    let settings = MemorySettings::new();
    settings
        .seed(
            &core_settings::SERVER_OVERLAY_ROOT,
            &Some(root.to_string_lossy().into_owned()),
        )
        .expect("overlay root setting");

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let sink = Arc::new(RecordingSink::default());
    let frames: Arc<dyn OverlayFrameSink> = if attach_sink {
        Arc::clone(&sink) as Arc<dyn OverlayFrameSink>
    } else {
        Arc::new(NoPages)
    };

    let service = OverlayServiceHandle::new(OverlayServiceParts {
        settings: Arc::new(settings) as Arc<dyn SettingsRepo>,
        bus: Arc::clone(&bus),
        ..parts(Arc::new(repo), frames)
    });

    Harness {
        _home: home,
        root,
        bus,
        sink,
        saved,
        retained,
        service,
    }
}

fn unshipped(id: &str) -> OverlayDefinition {
    definition_of_kind(id, UNSHIPPED_KIND)
}

mod regeneration {
    use super::*;

    #[derive(Debug, Clone, Copy)]
    enum Trigger {
        BootPass,
        SingleOverlay,
    }

    #[rstest]
    #[case::boot_pass(Trigger::BootPass)]
    #[case::single_overlay(Trigger::SingleOverlay)]
    #[tokio::test]
    async fn keeps_user_owned_source_file(#[case] trigger: Trigger) {
        let mut claimed = definition("sub-alert");
        claimed.source_overrides = vec![STYLE_FILE.to_owned()];
        let harness = harness(vec![claimed.clone()], false);
        harness.materialize_all().await;
        let directory = harness.directory_of(&claimed.id);
        let user_body = "#stage { opacity: 0.5; }\n";
        fs::write(directory.join(STYLE_FILE), user_body).unwrap();
        fs::write(directory.join(MARKUP_FILE), "stale markup").unwrap();

        match trigger {
            Trigger::BootPass => {
                harness.materialize_all().await;
            }
            Trigger::SingleOverlay => {
                harness
                    .service
                    .materialize(&claimed.id, &NeutralSamples)
                    .await
                    .expect("single overlay pass");
            }
        }

        assert_ne!(
            fs::read_to_string(directory.join(MARKUP_FILE)).unwrap(),
            "stale markup",
            "the pass regenerated nothing, so it proves nothing about overrides"
        );
        assert_eq!(
            fs::read_to_string(directory.join(STYLE_FILE)).unwrap(),
            user_body
        );
    }
}

mod materialize_pass {
    use super::*;

    fn with_unshipped_and_known() -> (Harness, OverlayDefinition, OverlayDefinition) {
        let unshipped = unshipped("vendor-box");
        let known = definition("sub-alert");
        let harness = harness(vec![unshipped.clone(), known.clone()], false);
        (harness, unshipped, known)
    }

    #[tokio::test]
    async fn counts_unavailable_kind_apart() {
        let (harness, _, _) = with_unshipped_and_known();

        assert_eq!(
            harness.materialize_all().await,
            MaterializePass {
                materialized: 1,
                unavailable: 1,
                failed: 0,
            }
        );
    }

    #[tokio::test]
    async fn builds_no_directory_for_unavailable_kind() {
        let (harness, unshipped, _) = with_unshipped_and_known();

        harness.materialize_all().await;

        assert!(!harness.root.join(unshipped.id.as_str()).exists());
    }

    #[tokio::test]
    async fn carries_on_past_unavailable_kind() {
        let (harness, _, known) = with_unshipped_and_known();

        harness.materialize_all().await;

        assert!(harness.directory_of(&known.id).join(CONFIG_FILE).exists());
    }

    #[tokio::test]
    async fn leaves_record_of_unavailable_kind_unwritten() {
        let (harness, unshipped, _) = with_unshipped_and_known();

        harness.materialize_all().await;

        assert!(harness.saved().iter().all(|d| d.id != unshipped.id));
    }

    fn with_stale_and_current() -> (Harness, OverlayDefinition) {
        let stale = definition("stale-box");
        let mut current = definition("current-box");
        current.generator_version = GENERATOR_VERSION;
        current.config_schema_version = current_schema(ALERT_KIND);
        (harness(vec![stale.clone(), current], false), stale)
    }

    #[tokio::test]
    async fn writes_back_only_stale_records() {
        let (harness, stale) = with_stale_and_current();

        harness.materialize_all().await;

        assert_eq!(
            harness
                .saved()
                .iter()
                .map(|d| d.id.clone())
                .collect::<Vec<_>>(),
            vec![stale.id]
        );
    }

    #[tokio::test]
    async fn stamps_stale_record_with_current_generator_version() {
        let (harness, _) = with_stale_and_current();

        harness.materialize_all().await;

        assert_eq!(harness.saved()[0].generator_version, GENERATOR_VERSION);
    }

    fn with_refused_and_good() -> (Harness, OverlayDefinition) {
        let mut refused = definition("sub-alert");
        refused.id = OverlayId::new("Not-A-Directory-Name");
        let good = definition("sub-alert");
        (harness(vec![refused, good.clone()], false), good)
    }

    #[tokio::test]
    async fn counts_failing_overlay() {
        let (harness, _) = with_refused_and_good();

        assert_eq!(
            harness.materialize_all().await,
            MaterializePass {
                materialized: 1,
                unavailable: 0,
                failed: 1,
            }
        );
    }

    #[tokio::test]
    async fn builds_overlays_after_failing_one() {
        let (harness, good) = with_refused_and_good();

        harness.materialize_all().await;

        assert!(harness.directory_of(&good.id).join(CONFIG_FILE).exists());
    }
}

mod kept_config {
    use super::*;

    const KEPT_CREDENTIAL: &str = "c0ffee00c0ffee00c0ffee00c0ffee00";
    const KEPT_FIELD: &str = "handWritten";
    const CREDENTIAL_FIELD: &str = "credential";

    fn with_kept_config() -> (Harness, OverlayDefinition, PathBuf) {
        let unshipped = unshipped("vendor-box");
        let harness = harness(vec![unshipped.clone()], false);
        let directory = harness.root.join(unshipped.id.as_str());
        fs::create_dir_all(&directory).unwrap();
        let kept = serde_json::json!({ CREDENTIAL_FIELD: KEPT_CREDENTIAL, KEPT_FIELD: true });
        fs::write(directory.join(CONFIG_FILE), kept.to_string()).unwrap();
        (harness, unshipped, directory)
    }

    fn read_config(directory: &Path) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(directory.join(CONFIG_FILE)).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn receives_stored_credential() {
        let (harness, unshipped, directory) = with_kept_config();

        harness.materialize_all().await;

        assert_eq!(
            read_config(&directory)[CREDENTIAL_FIELD].as_str(),
            Some(unshipped.credential.expose())
        );
    }

    #[tokio::test]
    async fn keeps_hand_written_fields() {
        let (harness, _, directory) = with_kept_config();

        harness.materialize_all().await;

        assert_eq!(
            read_config(&directory)[KEPT_FIELD],
            serde_json::Value::Bool(true)
        );
    }

    #[tokio::test]
    async fn refreshed_overlay_counts_as_unavailable() {
        let (harness, _, _) = with_kept_config();

        assert_eq!(
            harness.materialize_all().await,
            MaterializePass {
                materialized: 0,
                unavailable: 1,
                failed: 0,
            }
        );
    }

    #[cfg(unix)]
    mod symlinked {
        use super::*;

        fn with_symlinked_config() -> (Harness, PathBuf) {
            let unshipped = unshipped("vendor-box");
            let harness = harness(vec![unshipped.clone(), definition("sub-alert")], false);
            let directory = harness.root.join(unshipped.id.as_str());
            fs::create_dir_all(&directory).unwrap();
            let outside = harness.root.parent().unwrap().join("victim.json");
            fs::write(&outside, "{}").unwrap();
            std::os::unix::fs::symlink(&outside, directory.join(CONFIG_FILE)).unwrap();
            (harness, outside)
        }

        #[tokio::test]
        async fn counts_overlay_once_as_failed() {
            let (harness, _) = with_symlinked_config();

            assert_eq!(
                harness.materialize_all().await,
                MaterializePass {
                    materialized: 1,
                    unavailable: 0,
                    failed: 1,
                }
            );
        }

        #[tokio::test]
        async fn leaves_link_target_untouched() {
            let (harness, outside) = with_symlinked_config();

            harness.materialize_all().await;

            assert_eq!(fs::read_to_string(&outside).unwrap(), "{}");
        }
    }
}

mod materialize_one {
    use super::*;

    async fn fired(changes: &mut OverlayDefinitionChanges) -> bool {
        tokio::time::timeout(Duration::ZERO, changes.changed())
            .await
            .unwrap_or(false)
    }

    #[tokio::test]
    async fn reloads_rebuilt_page() {
        let stored = definition("sub-alert");
        let harness = harness(vec![stored.clone()], true);

        harness
            .service
            .materialize(&stored.id, &NeutralSamples)
            .await
            .expect("materialize");

        assert_eq!(harness.sink.reloads(), vec![stored.id]);
    }

    #[tokio::test]
    async fn signals_definition_change_for_rebuilt_overlay() {
        let stored = definition("sub-alert");
        let harness = harness(vec![stored.clone()], true);
        let mut changes = harness.service.definition_changes();

        harness
            .service
            .materialize(&stored.id, &NeutralSamples)
            .await
            .expect("materialize");

        assert!(fired(&mut changes).await);
    }

    #[tokio::test]
    async fn rejects_unknown_overlay() {
        let harness = harness(Vec::new(), true);

        let outcome = harness
            .service
            .materialize(&OverlayId::new("no-such-overlay"), &NeutralSamples)
            .await;

        assert!(outcome.is_err(), "{outcome:?}");
    }

    #[tokio::test]
    async fn signals_nothing_for_unknown_overlay() {
        let harness = harness(Vec::new(), true);
        let mut changes = harness.service.definition_changes();

        let _refused = harness
            .service
            .materialize(&OverlayId::new("no-such-overlay"), &NeutralSamples)
            .await;

        assert!(!fired(&mut changes).await);
    }
}

mod folder_removal {
    use super::*;

    async fn built() -> (Harness, OverlayId) {
        let stored = definition("sub-alert");
        let harness = harness(vec![stored.clone()], false);
        harness.materialize_all().await;
        (harness, stored.id)
    }

    #[tokio::test]
    async fn first_removal_deletes_folder() {
        let (harness, id) = built().await;
        let directory = harness.directory_of(&id);

        let removed = harness.service.remove_folder(&id).await.expect("ok");

        assert!(removed && !directory.exists());
    }

    #[tokio::test]
    async fn repeated_removal_reports_nothing_removed() {
        let (harness, id) = built().await;
        harness.service.remove_folder(&id).await.expect("ok");

        assert!(!harness.service.remove_folder(&id).await.expect("ok"));
    }

    #[tokio::test]
    async fn spares_shared_subtree() {
        let (harness, id) = built().await;

        harness.service.remove_folder(&id).await.expect("ok");

        assert!(
            harness
                .root
                .canonicalize()
                .unwrap()
                .join(RESERVED_DIRECTORY)
                .exists()
        );
    }
}

mod reload {
    use super::*;

    #[tokio::test]
    async fn names_only_targeted_overlay() {
        let harness = harness(Vec::new(), true);
        let target = OverlayId::new("sub-alert");

        harness.service.reload_page(&target).await;

        assert_eq!(harness.sink.reloads(), vec![target]);
    }

    #[tokio::test]
    async fn publishes_nothing_to_bus() {
        let harness = harness(Vec::new(), true);
        let mut subscription = harness.bus.subscribe();

        harness
            .service
            .reload_page(&OverlayId::new("sub-alert"))
            .await;

        assert!(
            subscription
                .try_recv()
                .expect("the bus stayed open")
                .is_none()
        );
    }
}

mod receivers {
    use super::*;

    #[rstest]
    #[case::nothing(0, 0, OverlayDelivery::NoPage)]
    #[case::only_preview_tabs(0, 2, OverlayDelivery::OnlyPreview { tabs: 2 })]
    #[case::only_browser_sources(3, 0, OverlayDelivery::Delivered { sources: 3 })]
    #[case::sources_and_preview_tabs(3, 2, OverlayDelivery::Delivered { sources: 3 })]
    fn outcome_reports_browser_sources_before_preview_tabs(
        #[case] sources: usize,
        #[case] preview_tabs: usize,
        #[case] expected: OverlayDelivery,
    ) {
        let reached = OverlayReceivers {
            sources,
            preview_tabs,
        };

        assert_eq!(reached.outcome(), expected);
    }
}

mod test_fire {
    use super::*;

    fn worded() -> OverlayDefinition {
        let mut stored = definition("sub-alert");
        stored.config = text_config(&[
            (HEADLINE_KEY, SAMPLE_HEADLINE),
            (SUBLINE_KEY, SAMPLE_SUBLINE),
        ]);
        stored
    }

    async fn fire(harness: &Harness, stored: &OverlayDefinition) -> TestFire {
        harness
            .service
            .test_fire_sample(&stored.id, &sample_of(stored), &NeutralSamples)
            .await
            .expect("a bound overlay samples its event")
    }

    #[tokio::test]
    async fn publishes_nothing_to_subscribers() {
        let stored = definition("sub-alert");
        let harness = harness(vec![stored.clone()], true);
        let mut subscription = harness.bus.subscribe();

        fire(&harness, &stored).await;

        assert!(
            subscription
                .try_recv()
                .expect("the bus stayed open")
                .is_none()
        );
    }

    #[tokio::test]
    async fn leaves_trace_in_recent_events() {
        let stored = definition("sub-alert");
        let harness = harness(vec![stored.clone()], true);

        fire(&harness, &stored).await;

        assert!(
            harness
                .bus
                .recent(8)
                .iter()
                .any(|event| event.kind == OVERLAY_TEST_FIRE_KIND)
        );
    }

    #[tokio::test]
    async fn delivers_one_plain_frame_to_its_overlay() {
        let stored = worded();
        let harness = harness(vec![stored.clone()], true);

        fire(&harness, &stored).await;

        assert_eq!(
            harness.sink.frames(),
            vec![ContentFrame {
                identity: stored.id.clone(),
                content: serde_json::json!({
                    HEADLINE_KEY: SAMPLE_HEADLINE,
                    SUBLINE_KEY: SAMPLE_SUBLINE,
                }),
                duration_ms: None,
            }]
        );
    }

    #[rstest]
    #[case::serving_page(true)]
    #[case::no_page(false)]
    #[tokio::test]
    async fn returns_content_page_would_receive(#[case] attach_sink: bool) {
        let stored = worded();
        let harness = harness(vec![stored.clone()], attach_sink);

        let fired = fire(&harness, &stored).await;

        assert_eq!(
            fired.content,
            text_config(&[
                (HEADLINE_KEY, SAMPLE_HEADLINE),
                (SUBLINE_KEY, SAMPLE_SUBLINE),
            ])
        );
    }

    #[rstest]
    #[case::serving_page(true, OverlayDelivery::Delivered { sources: 1 })]
    #[case::no_page(false, OverlayDelivery::NoPage)]
    #[tokio::test]
    async fn reports_where_it_landed(#[case] attach_sink: bool, #[case] expected: OverlayDelivery) {
        let stored = worded();
        let harness = harness(vec![stored.clone()], attach_sink);

        assert_eq!(fire(&harness, &stored).await.delivery, expected);
    }

    #[tokio::test]
    async fn plays_given_sample_over_stored_wording() {
        let mut stored = definition("sub-alert");
        stored.config = text_config(&[
            (HEADLINE_KEY, "stored headline"),
            (SUBLINE_KEY, "stored subline"),
        ]);
        let harness = harness(vec![stored.clone()], true);

        let fired = harness
            .service
            .test_fire_sample(
                &stored.id,
                &text_config(&[(HEADLINE_KEY, SAMPLE_HEADLINE)]),
                &NeutralSamples,
            )
            .await
            .expect("a bound overlay plays an explicit sample");

        assert_eq!(
            fired.content,
            text_config(&[(HEADLINE_KEY, SAMPLE_HEADLINE), (SUBLINE_KEY, "")])
        );
    }

    #[tokio::test]
    async fn rejects_unknown_overlay() {
        let harness = harness(Vec::new(), true);

        let refused = harness
            .service
            .test_fire_sample(
                &OverlayId::new("nobody"),
                &OverlayConfig::new(),
                &NeutralSamples,
            )
            .await;

        assert!(
            matches!(refused, Err(OverlayDeliveryError::UnknownOverlay(_))),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn rejects_unavailable_kind() {
        let stored = unshipped("vendor-box");
        let harness = harness(vec![stored.clone()], true);

        let refused = harness
            .service
            .test_fire_sample(&stored.id, &OverlayConfig::new(), &NeutralSamples)
            .await;

        assert!(
            matches!(
                refused,
                Err(OverlayDeliveryError::UnavailableOverlayKind { .. })
            ),
            "{refused:?}"
        );
    }

    async fn fire_refused(harness: &Harness, target: &str) {
        let outcome = harness
            .service
            .test_fire_sample(
                &OverlayId::new(target),
                &OverlayConfig::new(),
                &NeutralSamples,
            )
            .await;
        assert!(outcome.is_err(), "the fire was not refused: {outcome:?}");
    }

    #[rstest]
    #[case::unknown_overlay("nobody")]
    #[case::unavailable_kind("vendor-box")]
    #[tokio::test]
    async fn refused_fire_pushes_no_frame(#[case] target: &str) {
        let harness = harness(vec![unshipped("vendor-box")], true);

        fire_refused(&harness, target).await;

        assert!(harness.sink.frames().is_empty());
    }

    #[rstest]
    #[case::unknown_overlay("nobody")]
    #[case::unavailable_kind("vendor-box")]
    #[tokio::test]
    async fn refused_fire_publishes_nothing(#[case] target: &str) {
        let harness = harness(vec![unshipped("vendor-box")], true);
        let mut subscription = harness.bus.subscribe();

        fire_refused(&harness, target).await;

        assert!(
            subscription
                .try_recv()
                .expect("the bus stayed open")
                .is_none()
        );
    }

    #[tokio::test]
    async fn shows_chat_sample_that_filters_would_hide() {
        let sample_login = SampleContext::neutral()
            .args()
            .get("user_login")
            .and_then(Variant::as_str)
            .expect("the neutral sample names a sender")
            .to_owned();
        let mut stored = chat::filtering("chat");
        stored.config.extend(text_config(&[
            ("hidden_accounts", &sample_login),
            ("author", &sample_login),
            ("message", "!so ada"),
        ]));
        let harness = harness(vec![stored.clone()], true);

        fire(&harness, &stored).await;

        assert_eq!(harness.sink.frames().len(), 1);
    }
}

mod send {
    use super::*;

    fn worded_goal() -> OverlayDefinition {
        let mut stored = definition_of_kind("goal-box", GOAL_KIND);
        stored.config = text_config(&[
            (LABEL_KEY, "%label% goal"),
            (TARGET_KEY, "100"),
            (TEXT_COLOR_KEY, "green"),
        ]);
        stored
    }

    async fn send_step_fields(harness: &Harness, id: &OverlayId) -> OverlayDispatch {
        let args = ArgStack::new()
            .set("label".to_owned(), Variant::String("Sub".to_owned()))
            .set("bits".to_owned(), Variant::String("42".to_owned()));
        harness
            .service
            .send_to(
                id,
                &text_config(&[(VALUE_KEY, "%bits%"), (TEXT_COLOR_KEY, "red")]),
                &args,
                OverlaySendOptions {
                    duration_ms: Some(2_000),
                    caused_by: None,
                },
            )
            .await
            .expect("a bound overlay of a shipped kind accepts a send")
    }

    #[tokio::test]
    async fn applies_replacing_look_at_once() {
        let stored = worded_goal();
        let harness = harness(vec![stored.clone()], true);

        let delivered = send_step_fields(&harness, &stored.id).await;

        assert!(
            matches!(
                delivered,
                OverlayDispatch::Applied(OverlayDelivery::Delivered { sources: 1 })
            ),
            "{delivered:?}"
        );
    }

    #[tokio::test]
    async fn delivers_only_step_fields() {
        let stored = worded_goal();
        let harness = harness(vec![stored.clone()], true);

        send_step_fields(&harness, &stored.id).await;

        assert_eq!(
            harness.sink.frames(),
            vec![ContentFrame {
                identity: stored.id.clone(),
                content: serde_json::json!({
                    LABEL_KEY: "",
                    VALUE_KEY: "42",
                    TARGET_KEY: "",
                }),
                duration_ms: Some(2_000),
            }]
        );
    }

    #[tokio::test]
    async fn retains_delivered_content() {
        let stored = worded_goal();
        let harness = harness(vec![stored.clone()], true);

        send_step_fields(&harness, &stored.id).await;

        assert_eq!(
            harness.retained_for(&stored.id),
            Some(text_config(&[
                (LABEL_KEY, ""),
                (VALUE_KEY, "42"),
                (TARGET_KEY, ""),
            ]))
        );
    }

    #[tokio::test]
    async fn reports_no_page_when_nothing_serves() {
        let stored = definition_of_kind("goal-box", GOAL_KIND);
        let harness = harness(vec![stored.clone()], false);

        let delivered = harness
            .send(
                &stored.id,
                &text_config(&[(VALUE_KEY, "42")]),
                &ArgStack::new(),
            )
            .await;

        assert!(
            matches!(delivered, OverlayDispatch::Applied(OverlayDelivery::NoPage)),
            "{delivered:?}"
        );
    }

    #[tokio::test]
    async fn retains_content_when_nothing_serves() {
        let stored = definition_of_kind("goal-box", GOAL_KIND);
        let harness = harness(vec![stored.clone()], false);

        harness
            .send(
                &stored.id,
                &text_config(&[(VALUE_KEY, "42")]),
                &ArgStack::new(),
            )
            .await;

        assert!(harness.retained_for(&stored.id).is_some());
    }

    #[rstest]
    #[case::replacing_look(GOAL_KIND, true)]
    #[case::transient_look(ALERT_KIND, false)]
    #[case::appending_look(CHAT_KIND, false)]
    #[tokio::test]
    async fn retains_content_only_for_replacing_look(
        #[case] kind_id: &str,
        #[case] retained: bool,
    ) {
        let stored = definition_of_kind("box", kind_id);
        let harness = harness(vec![stored.clone()], true);

        harness
            .send(
                &stored.id,
                &text_config(&[(LABEL_KEY, "Sub goal"), (VALUE_KEY, "42")]),
                &ArgStack::new(),
            )
            .await;

        assert_eq!(harness.retained_for(&stored.id).is_some(), retained);
    }

    #[rstest]
    #[case::int(Variant::Int(42), serde_json::json!(42))]
    #[case::float(Variant::Float(0.5), serde_json::json!(0.5))]
    #[case::bool(Variant::Bool(true), serde_json::json!(true))]
    #[case::string(Variant::String("Sub goal".to_owned()), serde_json::json!("Sub goal"))]
    #[case::datetime(
        Variant::Datetime(OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap()),
        serde_json::json!("2023-11-14T22:13:20Z")
    )]
    #[case::array(
        Variant::Array(vec![Variant::Int(1), Variant::Bool(false)]),
        serde_json::json!([1, false])
    )]
    #[case::object(
        Variant::Object(BTreeMap::from([
            ("target".to_owned(), Variant::Int(100)),
            ("live".to_owned(), Variant::Bool(true)),
        ])),
        serde_json::json!({ "target": 100, "live": true })
    )]
    #[tokio::test]
    async fn variant_reaches_page_as_plain_json(
        #[case] held: Variant,
        #[case] expected: serde_json::Value,
    ) {
        let stored = definition_of_kind("goal-box", GOAL_KIND);
        let harness = harness(vec![stored.clone()], true);

        harness
            .send(
                &stored.id,
                &OverlayConfig::from([(VALUE_KEY.to_owned(), held)]),
                &ArgStack::new(),
            )
            .await;

        assert_eq!(harness.sink.frames()[0].content[VALUE_KEY], expected);
    }

    async fn refused_send(
        harness: &Harness,
        target: &str,
    ) -> Result<OverlayDispatch, OverlayDeliveryError> {
        harness
            .service
            .send_to(
                &OverlayId::new(target),
                &text_config(&[(VALUE_KEY, "42")]),
                &ArgStack::new(),
                OverlaySendOptions::default(),
            )
            .await
    }

    #[tokio::test]
    async fn rejects_unknown_overlay() {
        let harness = harness(Vec::new(), true);

        let refused = refused_send(&harness, "nobody").await;

        assert!(
            matches!(refused, Err(OverlayDeliveryError::UnknownOverlay(_))),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn rejects_unavailable_kind() {
        let harness = harness(vec![unshipped("vendor-box")], true);

        let refused = refused_send(&harness, "vendor-box").await;

        assert!(
            matches!(
                refused,
                Err(OverlayDeliveryError::UnavailableOverlayKind { .. })
            ),
            "{refused:?}"
        );
    }

    #[rstest]
    #[case::unknown_overlay("nobody")]
    #[case::unavailable_kind("vendor-box")]
    #[tokio::test]
    async fn refused_send_pushes_no_frame(#[case] target: &str) {
        let harness = harness(vec![unshipped("vendor-box")], true);

        let refused = refused_send(&harness, target).await;

        assert!(
            refused.is_err() && harness.sink.frames().is_empty(),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn refused_send_retains_nothing() {
        let stored = unshipped("vendor-box");
        let harness = harness(vec![stored.clone()], true);

        let refused = refused_send(&harness, "vendor-box").await;

        assert!(
            refused.is_err() && harness.retained_for(&stored.id).is_none(),
            "{refused:?}"
        );
    }
}

mod replay {
    use super::*;

    #[tokio::test]
    async fn reconnecting_page_receives_last_content_without_its_timer() {
        let stored = definition_of_kind("goal-box", GOAL_KIND);
        let harness = harness(vec![stored.clone()], true);
        harness
            .service
            .send_to(
                &stored.id,
                &text_config(&[(LABEL_KEY, "Sub goal"), (VALUE_KEY, "42")]),
                &ArgStack::new(),
                OverlaySendOptions {
                    duration_ms: Some(4_000),
                    caused_by: None,
                },
            )
            .await
            .expect("a bound overlay accepts content");
        let shown = harness.sink.frames()[0].content.clone();

        harness
            .service
            .overlay_connected(&stored.id, OverlayPage::new(1))
            .await;

        assert_eq!(
            harness.sink.frames()[1..],
            [ContentFrame {
                identity: stored.id.clone(),
                content: shown,
                duration_ms: None,
            }]
        );
    }

    #[tokio::test]
    async fn goal_page_connecting_first_receives_opening_content() {
        let mut stored = definition_of_kind("goal-box", GOAL_KIND);
        stored.config = text_config(&[
            (LABEL_KEY, "Bits goal"),
            (VALUE_KEY, "7"),
            (TARGET_KEY, "50"),
        ]);
        let harness = harness(vec![stored.clone()], true);

        harness
            .service
            .overlay_connected(&stored.id, OverlayPage::new(1))
            .await;

        assert_eq!(
            harness.sink.frames(),
            vec![ContentFrame {
                identity: stored.id.clone(),
                content: serde_json::json!({
                    LABEL_KEY: "Bits goal",
                    VALUE_KEY: "7",
                    TARGET_KEY: "50",
                }),
                duration_ms: None,
            }]
        );
    }

    #[rstest]
    #[case::alert_never_sent("sub-alert")]
    #[case::unknown_overlay("nobody")]
    #[tokio::test]
    async fn connect_replays_nothing_when_nothing_is_kept(#[case] target: &str) {
        let harness = harness(vec![definition("sub-alert")], true);

        harness
            .service
            .overlay_connected(&OverlayId::new(target), OverlayPage::new(1))
            .await;

        assert!(
            harness.sink.frames().is_empty(),
            "{:?}",
            harness.sink.frames()
        );
    }

    #[rstest]
    #[case::replacing_look(GOAL_KIND, 1)]
    #[case::transient_look(ALERT_KIND, 0)]
    #[case::appending_look(CHAT_KIND, 0)]
    #[case::unavailable_look(UNSHIPPED_KIND, 0)]
    #[tokio::test]
    async fn content_kept_by_earlier_look_replays_only_for_replacing_look(
        #[case] kind_id: &str,
        #[case] replayed: usize,
    ) {
        let stored = definition_of_kind("switched-look", kind_id);
        let harness = harness(vec![stored.clone()], true);
        harness.retained.lock().unwrap().push((
            stored.id.clone(),
            text_config(&[(LABEL_KEY, "Sub goal"), (VALUE_KEY, "42")]),
        ));

        harness
            .service
            .overlay_connected(&stored.id, OverlayPage::new(1))
            .await;

        assert_eq!(harness.sink.frames().len(), replayed);
    }
}

mod chat {
    use super::*;

    pub(super) fn filtering(id: &str) -> OverlayDefinition {
        let mut stored = definition_of_kind(id, CHAT_KIND);
        stored.config = OverlayConfig::from([
            ("hide_commands".to_owned(), Variant::Bool(true)),
            (
                "hidden_accounts".to_owned(),
                Variant::String("Nightbot".to_owned()),
            ),
        ]);
        stored
    }

    pub(super) fn chat_row(login: &str, message: &str) -> ArgStack {
        ArgStack::new()
            .set("user_login".to_owned(), Variant::String(login.to_owned()))
            .set(
                "message_text".to_owned(),
                Variant::String(message.to_owned()),
            )
    }

    #[rstest]
    #[case::hidden_account("nightbot", "hello")]
    #[case::command("viewer", "!so ada")]
    #[tokio::test]
    async fn withholds_filtered_row(#[case] login: &str, #[case] message: &str) {
        let stored = filtering("chat");
        let harness = harness(vec![stored.clone()], true);

        let dispatch = harness
            .send(&stored.id, &OverlayConfig::new(), &chat_row(login, message))
            .await;

        assert!(
            matches!(dispatch, OverlayDispatch::Withheld),
            "{dispatch:?}"
        );
    }

    #[rstest]
    #[case::hidden_account("nightbot", "hello")]
    #[case::command("viewer", "!so ada")]
    #[tokio::test]
    async fn filtered_row_never_reaches_page(#[case] login: &str, #[case] message: &str) {
        let stored = filtering("chat");
        let harness = harness(vec![stored.clone()], true);

        harness
            .send(&stored.id, &OverlayConfig::new(), &chat_row(login, message))
            .await;

        assert!(
            harness.sink.frames().is_empty(),
            "{:?}",
            harness.sink.frames()
        );
    }

    #[tokio::test]
    async fn row_filters_pass_reaches_page() {
        let stored = filtering("chat");
        let harness = harness(vec![stored.clone()], true);

        harness
            .send(
                &stored.id,
                &OverlayConfig::new(),
                &chat_row("viewer", "hello"),
            )
            .await;

        assert_eq!(harness.sink.frames().len(), 1);
    }

    #[tokio::test]
    async fn removal_reaches_every_enabled_chat_overlay_only() {
        let chat = definition_of_kind("chat", CHAT_KIND);
        let other_chat = definition_of_kind("other-chat", CHAT_KIND);
        let mut disabled_chat = definition_of_kind("off-chat", CHAT_KIND);
        disabled_chat.enabled = false;
        let alert = definition_of_kind("alert", ALERT_KIND);
        let harness = harness(
            vec![chat.clone(), other_chat.clone(), disabled_chat, alert],
            true,
        );
        let removal = RowRemoval {
            platform: PlatformId::Twitch,
            scope: RowRemovalScope::Message {
                message_id: "m-1".to_owned(),
            },
        };

        harness.service.remove_chat_rows(&removal).await;

        assert_eq!(
            harness.sink.removals(),
            vec![(chat.id, removal.clone()), (other_chat.id, removal)]
        );
    }

    #[tokio::test]
    async fn removal_sends_no_content_frame() {
        let harness = harness(vec![definition_of_kind("chat", CHAT_KIND)], true);

        harness
            .service
            .remove_chat_rows(&RowRemoval {
                platform: PlatformId::Twitch,
                scope: RowRemovalScope::Platform,
            })
            .await;

        assert!(harness.sink.frames().is_empty());
    }

    #[tokio::test]
    async fn platform_clear_reaches_every_enabled_chat_overlay_only() {
        let chat = definition_of_kind("chat", CHAT_KIND);
        let mut disabled_chat = definition_of_kind("off-chat", CHAT_KIND);
        disabled_chat.enabled = false;
        let alert = definition_of_kind("alert", ALERT_KIND);
        let harness = harness(vec![chat.clone(), disabled_chat, alert], true);

        harness
            .service
            .clear_platform_chat_rows(PlatformId::Kick)
            .await;

        assert_eq!(
            harness.sink.removals(),
            vec![(
                chat.id,
                RowRemoval {
                    platform: PlatformId::Kick,
                    scope: RowRemovalScope::Platform,
                }
            )]
        );
    }
}

mod chat_avatars {
    use super::*;

    const AVATAR_KEY: &str = "avatar";
    const VIEWER_ID: &str = "42";
    const VIEWER_IMAGE: &str = "https://static-cdn.jtvnw.net/jtv_user_pictures/42.png";

    struct OneViewerSource;

    #[async_trait]
    impl ViewerAvatarSource for OneViewerSource {
        fn batch_limit(&self) -> usize {
            100
        }

        async fn avatars(&self, viewer_ids: &[String]) -> AvatarLookup {
            AvatarLookup::Answered(
                viewer_ids
                    .iter()
                    .filter(|id| id.as_str() == VIEWER_ID)
                    .map(|id| (id.clone(), VIEWER_IMAGE.to_owned()))
                    .collect(),
            )
        }
    }

    fn avatar_chat(id: &str, enabled: bool) -> OverlayDefinition {
        let mut stored = definition_of_kind(id, CHAT_KIND);
        stored.enabled = enabled;
        stored.config = OverlayConfig::from([("show_avatars".to_owned(), Variant::Bool(true))]);
        stored
    }

    fn viewer_slot() -> ChatAvatarSlot {
        ChatAvatarSlot {
            platform: PlatformId::Twitch,
            user_id: VIEWER_ID.to_owned(),
        }
    }

    async fn send_row(harness: &Harness, id: &OverlayId) {
        harness
            .send(
                id,
                &text_config(&[("platform", "twitch"), ("user_id", VIEWER_ID)]),
                &chat::chat_row("viewer", "hello"),
            )
            .await;
    }

    #[tokio::test]
    async fn known_viewer_avatar_rides_in_row_content() {
        let stored = avatar_chat("chat", true);
        let harness = harness(vec![stored.clone()], true);
        let avatars = harness.service.chat_avatars();
        avatars.register(PlatformId::Twitch, Arc::new(OneViewerSource));
        avatars.ask(viewer_slot());
        avatars.resolve_batch(PlatformId::Twitch).await;

        send_row(&harness, &stored.id).await;

        assert_eq!(
            harness.sink.frames()[0].content[AVATAR_KEY],
            serde_json::json!(VIEWER_IMAGE)
        );
    }

    #[tokio::test]
    async fn unknown_viewer_avatar_leaves_row_blank() {
        let stored = avatar_chat("chat", true);
        let harness = harness(vec![stored.clone()], true);
        harness
            .service
            .chat_avatars()
            .register(PlatformId::Twitch, Arc::new(OneViewerSource));

        send_row(&harness, &stored.id).await;

        assert_eq!(
            harness.sink.frames()[0].content[AVATAR_KEY],
            serde_json::json!("")
        );
    }

    #[tokio::test]
    async fn looked_up_avatar_reaches_every_enabled_chat_overlay_only() {
        let first = avatar_chat("chat-a", true);
        let disabled = avatar_chat("chat-off", false);
        let alert = definition("alert");
        let last = avatar_chat("chat-b", true);
        let harness = harness(vec![first.clone(), disabled, alert, last.clone()], true);
        harness
            .service
            .chat_avatars()
            .register(PlatformId::Twitch, Arc::new(OneViewerSource));

        send_row(&harness, &first.id).await;
        tokio::time::timeout(Duration::from_secs(30), async {
            while !harness.sink.avatars().iter().any(|(id, _)| id == &last.id) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the looked-up avatar never reached the last chat overlay");

        let fill = RowAvatar {
            slot: viewer_slot(),
            url: VIEWER_IMAGE.to_owned(),
        };
        assert_eq!(
            harness.sink.avatars(),
            vec![(first.id.clone(), fill.clone()), (last.id.clone(), fill)]
        );
    }
}

mod audio {
    use super::*;

    const CLIP_ID: &str = "5f2a";
    const CLIP_PATH: &str = "/audio/v1/clip/n3Zq";
    const REPORT_PATH: &str = "/audio/v1/report/n3Zq";
    const CLIP_MEDIA_TYPE: &str = "audio/wav";
    const CLIP_DURATION_MS: u64 = 2_500;

    fn announcement() -> OverlayConfig {
        announcement_content(&AudioAnnouncement {
            clip_id: CLIP_ID,
            clip_path: CLIP_PATH,
            report_path: REPORT_PATH,
            media_type: CLIP_MEDIA_TYPE,
            duration_ms: CLIP_DURATION_MS,
        })
    }

    #[rstest]
    #[case::blank(BLANK_KIND)]
    #[case::alert(ALERT_KIND)]
    #[case::goal(GOAL_KIND)]
    #[case::chat(CHAT_KIND)]
    #[case::unavailable(UNSHIPPED_KIND)]
    #[tokio::test]
    async fn reaches_any_look_untouched(#[case] kind_id: &str) {
        let receiver = definition_of_kind("receiver", kind_id);
        let harness = harness(vec![receiver.clone()], true);

        harness
            .service
            .deliver_audio(&receiver.id, announcement())
            .await
            .expect("any stored overlay can carry audio");

        assert_eq!(
            harness.sink.frames(),
            vec![ContentFrame {
                identity: receiver.id.clone(),
                content: serde_json::json!({
                    "clip_id": CLIP_ID,
                    "clip_path": CLIP_PATH,
                    "report_path": REPORT_PATH,
                    "clip_media_type": CLIP_MEDIA_TYPE,
                    "clip_duration_ms": CLIP_DURATION_MS,
                }),
                duration_ms: None,
            }]
        );
    }

    #[tokio::test]
    async fn leaves_retained_content_of_replacing_look_unchanged() {
        let goal = definition_of_kind("goal-box", GOAL_KIND);
        let harness = harness(vec![goal.clone()], true);
        harness
            .send(
                &goal.id,
                &text_config(&[(VALUE_KEY, "42")]),
                &ArgStack::new(),
            )
            .await;
        let shown = harness.retained_for(&goal.id);

        harness
            .service
            .deliver_audio(&goal.id, announcement())
            .await
            .expect("a goal can carry audio");

        assert_eq!(harness.retained_for(&goal.id), shown);
    }

    #[tokio::test]
    async fn rejects_unknown_overlay() {
        let harness = harness(Vec::new(), true);

        let refused = harness
            .service
            .deliver_audio(&OverlayId::new("nobody"), announcement())
            .await;

        assert!(
            matches!(refused, Err(OverlayDeliveryError::UnknownOverlay(_))),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn refused_audio_pushes_no_frame() {
        let harness = harness(Vec::new(), true);

        let refused = harness
            .service
            .deliver_audio(&OverlayId::new("nobody"), announcement())
            .await;

        assert!(
            refused.is_err() && harness.sink.frames().is_empty(),
            "{refused:?}"
        );
    }
}

mod root_setting {
    use super::*;

    #[rstest]
    #[case::absent(|_: &MemorySettings| {})]
    #[case::empty(|settings: &MemorySettings| settings.seed_raw(&core_settings::SERVER_OVERLAY_ROOT, ""))]
    #[case::unreadable(|settings: &MemorySettings| settings.fail_reads(true))]
    #[tokio::test]
    async fn falls_back_to_default_directory(#[case] arrange: fn(&MemorySettings)) {
        let settings = MemorySettings::new();
        arrange(&settings);
        let service = OverlayServiceHandle::new(OverlayServiceParts {
            default_root: PathBuf::from("/default/overlays"),
            settings: Arc::new(settings) as Arc<dyn SettingsRepo>,
            ..parts(Arc::new(MockOverlayRepo::new()), Arc::new(NoPages))
        });

        assert_eq!(service.root().await, PathBuf::from("/default/overlays"));
    }
}

mod enabled {
    use super::*;

    #[tokio::test]
    async fn disable_revokes_connected_page() {
        let stored = definition("sub-alert");
        let harness = harness(vec![stored.clone()], true);

        harness
            .service
            .set_enabled(&stored.id, false)
            .await
            .expect("the disable persists");

        assert_eq!(harness.sink.revoked(), vec![stored.id]);
    }

    #[tokio::test]
    async fn enable_revokes_nothing() {
        let stored = definition("sub-alert");
        let harness = harness(vec![stored.clone()], true);

        harness
            .service
            .set_enabled(&stored.id, true)
            .await
            .expect("the enable persists");

        assert!(harness.sink.revoked().is_empty());
    }
}

mod connect_fanout {
    use super::*;

    type Heard = Arc<Mutex<Vec<(&'static str, OverlayId, OverlayPage)>>>;

    struct NamedListener {
        name: &'static str,
        heard: Heard,
    }

    #[async_trait]
    impl OverlayConnectListener for NamedListener {
        async fn overlay_connected(&self, identity: &OverlayId, page: OverlayPage) {
            self.heard
                .lock()
                .unwrap()
                .push((self.name, identity.clone(), page));
        }
    }

    #[tokio::test]
    async fn tells_every_listener_connected_page_in_given_order() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let listener = |name| {
            Arc::new(NamedListener {
                name,
                heard: Arc::clone(&heard),
            }) as Arc<dyn OverlayConnectListener>
        };
        let fanout = OverlayConnectFanout::new(vec![listener("replay"), listener("catch-up")]);
        let id = OverlayId::new("donation-alert");

        fanout.overlay_connected(&id, OverlayPage::new(9)).await;

        assert_eq!(
            heard.lock().unwrap().clone(),
            vec![
                ("replay", id.clone(), OverlayPage::new(9)),
                ("catch-up", id, OverlayPage::new(9))
            ]
        );
    }
}

mod save {
    use super::*;

    fn unknown_choice() -> OverlayDefinition {
        let mut stored = definition_of_kind("chat", CHAT_KIND);
        stored.config_schema_version = current_schema(CHAT_KIND);
        stored.config = text_config(&[(POSITION_KEY, "middle")]);
        stored
    }

    #[tokio::test]
    async fn rejects_choice_look_does_not_offer() {
        let harness = harness(Vec::new(), false);

        let refused = harness.service.save(&unknown_choice()).await;

        assert!(
            matches!(
                refused,
                Err(OverlayDeliveryError::Overlay(
                    OverlayError::UnknownChoice { .. }
                ))
            ),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn rejects_unavailable_kind() {
        let harness = harness(Vec::new(), false);

        let refused = harness.service.save(&unshipped("vendor")).await;

        assert!(
            matches!(
                refused,
                Err(OverlayDeliveryError::Overlay(OverlayError::UnknownKind(_)))
            ),
            "{refused:?}"
        );
    }

    #[rstest]
    #[case::unknown_choice(unknown_choice())]
    #[case::unavailable_kind(unshipped("vendor"))]
    #[tokio::test]
    async fn refused_save_writes_nothing(#[case] stored: OverlayDefinition) {
        let harness = harness(Vec::new(), false);

        let refused = harness.service.save(&stored).await;

        assert!(
            refused.is_err() && harness.saved().is_empty(),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn writes_accepted_definition_unchanged() {
        let harness = harness(Vec::new(), false);
        let mut valid = definition_of_kind("chat", CHAT_KIND);
        valid.config_schema_version = current_schema(CHAT_KIND);
        valid.config = text_config(&[(POSITION_KEY, "top")]);

        harness.service.save(&valid).await.unwrap();

        assert_eq!(harness.saved(), vec![valid]);
    }
}

mod config_write {
    use super::*;

    const REISSUED_CREDENTIAL: &str = "9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b";

    struct ChangesAfterRead {
        held: Mutex<OverlayDefinition>,
    }

    impl ChangesAfterRead {
        fn held(&self) -> OverlayDefinition {
            self.held.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl OverlayRepo for ChangesAfterRead {
        async fn list(&self) -> Result<Vec<OverlayDefinition>, StorageError> {
            Ok(vec![self.held()])
        }

        async fn get(&self, _: &OverlayId) -> Result<Option<OverlayDefinition>, StorageError> {
            let mut held = self.held.lock().unwrap();
            let read = held.clone();
            held.enabled = false;
            held.credential = OverlayCredential::new(REISSUED_CREDENTIAL);
            Ok(Some(read))
        }

        async fn get_by_credential(
            &self,
            _: &OverlayCredential,
        ) -> Result<Option<OverlayDefinition>, StorageError> {
            Ok(None)
        }

        async fn create(
            &self,
            _: &str,
            _: &str,
            _: u32,
        ) -> Result<OverlayDefinition, StorageError> {
            Err(StorageError::NotFound {
                key: "create".to_owned(),
            })
        }

        async fn reissue_all_credentials(&self) -> Result<Vec<OverlayId>, StorageError> {
            Ok(Vec::new())
        }

        async fn save(&self, definition: &OverlayDefinition) -> Result<(), StorageError> {
            *self.held.lock().unwrap() = definition.clone();
            Ok(())
        }

        async fn update_config(
            &self,
            _: &OverlayId,
            config: &OverlayConfig,
        ) -> Result<bool, StorageError> {
            self.held.lock().unwrap().config = config.clone();
            Ok(true)
        }

        async fn set_enabled(&self, _: &OverlayId, _: bool) -> Result<bool, StorageError> {
            Ok(false)
        }

        async fn delete(&self, _: &OverlayId) -> Result<bool, StorageError> {
            Ok(false)
        }

        async fn get_retained_content(
            &self,
            _: &OverlayId,
        ) -> Result<Option<OverlayConfig>, StorageError> {
            Ok(None)
        }

        async fn set_retained_content(
            &self,
            _: &OverlayId,
            _: &OverlayConfig,
        ) -> Result<(), StorageError> {
            Ok(())
        }
    }

    fn max_margin() -> OverlayConfig {
        OverlayConfig::from([(
            forge_overlay::config::MARGIN_TOP.to_owned(),
            Variant::Int(forge_overlay::config::MARGIN_MAX_PERCENT),
        )])
    }

    async fn raced_write() -> OverlayDefinition {
        let mut stored = definition("alert");
        stored.config_schema_version = current_schema(ALERT_KIND);
        let store = Arc::new(ChangesAfterRead {
            held: Mutex::new(stored.clone()),
        });
        let service = OverlayServiceHandle::new(parts(
            Arc::clone(&store) as Arc<dyn OverlayRepo>,
            Arc::new(NoPages),
        ));

        let written = service.update_config(&stored.id, &max_margin()).await;

        assert!(matches!(written, Ok(true)), "got {written:?}");
        store.held()
    }

    #[tokio::test]
    async fn stores_written_config() {
        assert_eq!(raced_write().await.config, max_margin());
    }

    #[tokio::test]
    async fn keeps_disable_landing_after_read() {
        assert!(!raced_write().await.enabled);
    }

    #[tokio::test]
    async fn keeps_credential_reissued_after_read() {
        assert_eq!(raced_write().await.credential.expose(), REISSUED_CREDENTIAL);
    }

    #[tokio::test]
    async fn reports_miss_for_unknown_overlay() {
        let harness = harness(Vec::new(), false);

        let written = harness
            .service
            .update_config(&OverlayId::new("gone"), &OverlayConfig::new())
            .await;

        assert!(matches!(written, Ok(false)), "got {written:?}");
    }

    #[tokio::test]
    async fn refused_config_stores_nothing() {
        let mut repo = MockOverlayRepo::new();
        let overlay = definition("alert");
        repo.expect_get()
            .returning(move |_| Ok(Some(overlay.clone())));
        repo.expect_update_config().never();
        let service = OverlayServiceHandle::new(parts(Arc::new(repo), Arc::new(NoPages)));
        let invalid = OverlayConfig::from([(
            forge_overlay::config::MARGIN_TOP.to_owned(),
            Variant::Int(forge_overlay::config::MARGIN_MAX_PERCENT + 1),
        )]);

        let written = service
            .update_config(&OverlayId::new("alert"), &invalid)
            .await;

        assert!(written.is_err(), "got {written:?}");
    }
}

mod source_override {
    use super::*;

    const REFUSED_FILE: &str = "../escape.html";

    async fn write_refused(harness: &Harness, id: &OverlayId) {
        let written = harness
            .service
            .write_override(id, REFUSED_FILE, "<p>edit</p>".to_owned())
            .await;
        assert!(written.is_err(), "the write was not refused: {written:?}");
    }

    #[tokio::test]
    async fn refused_new_override_is_taken_back() {
        let overlay = definition("override-new");
        let harness = harness(vec![overlay.clone()], true);

        write_refused(&harness, &overlay.id).await;

        assert_eq!(
            harness
                .saved()
                .into_iter()
                .map(|saved| saved.source_overrides)
                .collect::<Vec<_>>(),
            vec![vec![REFUSED_FILE.to_owned()], Vec::new()]
        );
    }

    #[tokio::test]
    async fn refused_new_override_reloads_no_page() {
        let overlay = definition("override-new");
        let harness = harness(vec![overlay.clone()], true);

        write_refused(&harness, &overlay.id).await;

        assert!(harness.sink.reloads().is_empty());
    }

    #[tokio::test]
    async fn refused_held_override_changes_no_record() {
        let mut overlay = definition("override-held");
        overlay.source_overrides = vec![REFUSED_FILE.to_owned()];
        let harness = harness(vec![overlay.clone()], true);

        write_refused(&harness, &overlay.id).await;

        assert!(harness.saved().is_empty());
    }

    #[tokio::test]
    async fn unknown_overlay_reports_nothing_written() {
        let harness = harness(Vec::new(), true);

        let written = harness
            .service
            .write_override(&OverlayId::new("gone"), MARKUP_FILE, String::new())
            .await;

        assert!(!written.unwrap());
    }

    #[tokio::test]
    async fn unknown_overlay_records_nothing() {
        let harness = harness(Vec::new(), true);

        let _missed = harness
            .service
            .write_override(&OverlayId::new("gone"), MARKUP_FILE, String::new())
            .await;

        assert!(harness.saved().is_empty());
    }

    async fn landed() -> (Harness, usize) {
        let overlay = definition("override-landed");
        let harness = harness(vec![overlay.clone()], true);
        harness
            .service
            .materialize(&overlay.id, &NeutralSamples)
            .await
            .unwrap();
        let reloads_before = harness.sink.reloads().len();
        let written = harness
            .service
            .write_override(&overlay.id, STYLE_FILE, "p {}".to_owned())
            .await;
        assert!(written.unwrap());
        (harness, reloads_before)
    }

    #[tokio::test]
    async fn landed_override_is_recorded_once() {
        let (harness, _) = landed().await;

        assert_eq!(
            harness
                .saved()
                .last()
                .map(|saved| saved.source_overrides.clone()),
            Some(vec![STYLE_FILE.to_owned()])
        );
    }

    #[tokio::test]
    async fn landed_override_reloads_page() {
        let (harness, reloads_before) = landed().await;

        assert_eq!(harness.sink.reloads().len(), reloads_before + 1);
    }
}

mod definition_changes {
    use super::*;

    fn service_whose_store_changed(changed: bool) -> OverlayServiceHandle {
        let mut repo = MockOverlayRepo::new();
        repo.expect_delete().returning(move |_| Ok(changed));
        repo.expect_set_enabled().returning(move |_, _| Ok(changed));
        service(repo, Arc::default())
    }

    async fn fired(changes: &mut OverlayDefinitionChanges) -> bool {
        tokio::time::timeout(Duration::ZERO, changes.changed())
            .await
            .unwrap_or(false)
    }

    #[rstest]
    #[case::delete(Lifecycle::Delete)]
    #[case::disable(Lifecycle::Disable)]
    #[tokio::test]
    async fn signal_when_store_changed(#[case] change: Lifecycle) {
        let service = service_whose_store_changed(true);
        let mut changes = service.definition_changes();

        change.apply(&service, &OverlayId::new(STAGE)).await;

        assert!(fired(&mut changes).await);
    }

    #[rstest]
    #[case::delete(Lifecycle::Delete)]
    #[case::disable(Lifecycle::Disable)]
    #[tokio::test]
    async fn stay_silent_when_store_unchanged(#[case] change: Lifecycle) {
        let service = service_whose_store_changed(false);
        let mut changes = service.definition_changes();

        change.apply(&service, &OverlayId::new(STAGE)).await;

        assert!(!fired(&mut changes).await);
    }
}
