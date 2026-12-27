#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::{empty_documents, entry, file_named_anywhere, files_under, sha256_hex};

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{Event, EventSource};
use forge_overlay::{CONTENT_SCHEMA_KEY, OverlayKindRegistry, SHOW_IMAGE, register_builtin_kinds};
use forge_paths::OVERLAYS_DIR_NAME;
use forge_registry::{
    FormRefinement, RunContext, StepCatalogEntry, SubActionCategory, SubActionRegistry,
    SubActionRunner, TriggerRegistry,
};
use forge_speech_types::{
    AliasId, AliasState, AssignmentStrategy, EngineId, IgnoreProfile, VoiceAlias, VoiceId,
};
use forge_storage::settings::core_settings;
use forge_storage::{
    BanLedgerEntry, BanLedgerKey, BanOrigin, CredentialId, DATABASE_FILE_NAME, DataProvider,
    EXPECTED_SCHEMA_VERSION, LatestRecord, MediaFormat, OverlayId, RowClasses, ScriptRecord,
    ScriptRepo, SettingDisclosure, SettingEncoding, SettingPortability, SettingSkip, SettingSpec,
    SettingsCatalog, StoredDonation, TtsPipelineSettings, Viewer, ViewerMessage,
};
use forge_storage_sqlite::{SqliteBackend, SqliteDatabaseFileSchema};
use forge_transfer::{
    ActionDocument, BUNDLE_FORMAT_VERSION, BundleKind, ClosureRegistries, ContentEntry,
    MANIFEST_ENTRY_NAME, MediaDocument, OverlayDocument, PACK_DOCUMENTS_VERSION, PackDocuments,
    QueueDocument, SETUP_DOCUMENTS_VERSION, SetupDocuments, SetupExportRequest, SetupImportOutcome,
    SetupImportRequest, SetupLivePart, SetupManifest, SetupQueueChanges, SkippedSetting,
    StageRequest, StepDocument, TransferError, TriggerDocument, TtsDocument, VoicesDocument,
    apply_setup_import, backups_dir, setup_staging_root, stage_full_restore, stage_pack,
    stage_setup, write_setup,
};
use forge_types::{
    Action, ActionId, ArgStack, CurrencyCode, DEFAULT_QUEUE_ID, Donation, DonationOrigin, Donor,
    EventId, ExecutionMode, IntegrationId, ModerationMarks, MoneyAmount, PermissionRung,
    PlatformId, Queue, QueueId, ScriptContract, ScriptId, SubActionConfig, SubActionTelemetry,
    TriggerConfig, TriggerInstance, TriggerInstanceId, UnifiedChatRow, Variant,
};
use rstest::rstest;
use sqlx::Connection;
use tempfile::TempDir;
use time::OffsetDateTime;

const SEND_STEP: &str = "fixture.send";
const SEND_TARGET_KEY: &str = "overlay";
const DOCUMENTS_ENTRY: &str = "setup/documents.json";
const MEDIA_FILE: &str = "setup/media/0";
const OVERLAY_FILE: &str = "setup/overlays/0/payload.css";
const ESCAPE_NAME: &str = "escape.css";
const UNCLASSIFIED_KEY: &str = "ui.last_note";
const PORTABLE_THEME: &str = "setup-theme";
const PORTABLE_VERBATIM: RowClasses = RowClasses {
    portability: SettingPortability::Portable,
    disclosure: SettingDisclosure::Verbatim,
};
const PORTABLE_PRESENCE: RowClasses = RowClasses {
    portability: SettingPortability::Portable,
    disclosure: SettingDisclosure::Presence,
};
const MACHINE_LOCAL_WITHHELD: RowClasses = RowClasses {
    portability: SettingPortability::MachineLocal,
    disclosure: SettingDisclosure::Withheld,
};
const ENGINE_PARAMS_PIPER: &str = "tts.engine_params.piper";
const OWNER_PORTABLE: SettingSpec = SettingSpec::exact(
    "owner.portable_flag",
    SettingEncoding::Flag,
    SettingPortability::Portable,
    SettingDisclosure::Verbatim,
);
const OWNER_MACHINE_LOCAL: SettingSpec = SettingSpec::exact(
    "owner.machine_local_path",
    SettingEncoding::Text,
    SettingPortability::MachineLocal,
    SettingDisclosure::Presence,
);

struct SendStep;

impl StepCatalogEntry for SendStep {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        SEND_STEP
    }
    fn summary(&self) -> &str {
        SEND_STEP
    }
    fn search_text(&self) -> &str {
        SEND_STEP
    }
    fn icon_name(&self) -> &str {
        SEND_STEP
    }
}

#[async_trait]
impl SubActionRunner for SendStep {
    fn id(&self) -> &str {
        SEND_STEP
    }

    fn config_refinement(&self) -> Option<FormRefinement> {
        Some(FormRefinement {
            selector_key: SEND_TARGET_KEY,
            schema_key: CONTENT_SCHEMA_KEY,
        })
    }

    async fn execute(
        &self,
        _: &SubActionConfig,
        _: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        unreachable!("setup steps are rewritten, never run")
    }
}
const HOLD_CEILING: SettingSpec = SettingSpec::exact(
    "hotkey.hold_ceiling",
    SettingEncoding::Text,
    SettingPortability::Portable,
    SettingDisclosure::Verbatim,
);
const KEYBOARD_SHORTCUTS: SettingSpec = SettingSpec::exact(
    "hotkey.keyboard_shortcuts",
    SettingEncoding::Json,
    SettingPortability::Portable,
    SettingDisclosure::Verbatim,
);
const SHORTCUT_OVERRIDE: &str = r#"{"palette.open":{"chord":"Ctrl+K","enabled":true}}"#;

type Settings = BTreeMap<String, String>;
type StoredRows = BTreeMap<String, (String, RowClasses)>;

struct Store {
    dir: TempDir,
    provider: Arc<dyn DataProvider>,
    sqlite: Arc<SqliteBackend>,
    settings_catalog: SettingsCatalog,
}

fn owner_registered_catalog() -> SettingsCatalog {
    let mut catalog = SettingsCatalog::core();
    catalog
        .register(&[
            OWNER_PORTABLE,
            OWNER_MACHINE_LOCAL,
            HOLD_CEILING,
            KEYBOARD_SHORTCUTS,
        ])
        .unwrap();
    catalog
}

impl Store {
    async fn open() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let backend = common::open_backend(dir.path()).await;
        let sqlite = Arc::new(backend);
        Self {
            dir,
            provider: Arc::clone(&sqlite) as Arc<dyn DataProvider>,
            sqlite,
            settings_catalog: owner_registered_catalog(),
        }
    }

    fn data_dir(&self) -> &Path {
        self.dir.path()
    }

    fn overlay_root(&self) -> PathBuf {
        self.data_dir().join(OVERLAYS_DIR_NAME)
    }

    fn blocked_overlay_root(&self) -> PathBuf {
        let blocked = self.data_dir().join("overlays-blocked");
        std::fs::write(&blocked, b"not a directory").unwrap();
        blocked
    }

    async fn set(&self, pairs: &[(&str, &str)]) {
        for (k, v) in pairs {
            self.seed(k, v, None).await;
        }
    }

    async fn seed(&self, key: &str, value: &str, classes: Option<RowClasses>) {
        self.sqlite
            .seed_foreign_setting(key, value, classes)
            .await
            .unwrap();
    }

    async fn stored_rows(&self) -> StoredRows {
        self.sqlite
            .stored_setting_rows()
            .await
            .unwrap()
            .into_iter()
            .map(|row| (row.key, (row.value, row.classes)))
            .collect()
    }

    async fn settings(&self) -> Settings {
        self.stored_rows()
            .await
            .into_iter()
            .map(|(key, (value, _))| (key, value))
            .collect()
    }

    async fn side_connection(&self) -> sqlx::SqliteConnection {
        sqlx::SqliteConnection::connect(&format!(
            "sqlite://{}",
            self.data_dir().join(DATABASE_FILE_NAME).display()
        ))
        .await
        .unwrap()
    }

    async fn refuse(&self, statement: &str, table: &str) {
        let mut connection = self.side_connection().await;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE TRIGGER refuse_{table} BEFORE {statement} ON {table} \
             BEGIN SELECT RAISE(ABORT, 'refused'); END"
        )))
        .execute(&mut connection)
        .await
        .unwrap();
    }

    async fn import(&self, bundle: PathBuf) -> Result<SetupImportOutcome, TransferError> {
        self.import_with(bundle, self.overlay_root(), &[]).await
    }

    async fn import_with(
        &self,
        bundle: PathBuf,
        overlay_root: PathBuf,
        hotkey_settings: &[SettingSpec],
    ) -> Result<SetupImportOutcome, TransferError> {
        let mut sub_actions = SubActionRegistry::new();
        sub_actions.register(Box::new(SendStep)).unwrap();
        let triggers = TriggerRegistry::new();
        let mut overlays = OverlayKindRegistry::new();
        register_builtin_kinds(&mut overlays).unwrap();
        let staged = stage_setup(bundle, self.data_dir().to_path_buf()).await?;
        apply_setup_import(SetupImportRequest {
            provider: Arc::clone(&self.provider),
            settings_catalog: &self.settings_catalog,
            hotkey_settings,
            registries: ClosureRegistries {
                sub_actions: &sub_actions,
                triggers: &triggers,
                overlays: &overlays,
            },
            staged: &staged,
            data_dir: self.data_dir().to_path_buf(),
            overlay_root,
        })
        .await
    }

    async fn export(&self) -> PathBuf {
        write_setup(SetupExportRequest {
            provider: Arc::clone(&self.provider),
            overlay_root: self.overlay_root(),
            destination: self
                .data_dir()
                .join(format!("{}.forgebundle", ulid::Ulid::generate())),
        })
        .await
        .unwrap()
    }

    async fn queue_ids(&self) -> Vec<QueueId> {
        self.provider
            .queue_repo()
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|queue| queue.id)
            .collect()
    }

    async fn overlay_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .provider
            .overlay_repo()
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|overlay| overlay.id.as_str().to_owned())
            .collect();
        ids.sort();
        ids
    }

    async fn snapshot_count(&self) -> usize {
        std::fs::read_dir(backups_dir(self.data_dir()))
            .map(|entries| entries.count())
            .unwrap_or(0)
    }
}

fn empty_setup() -> SetupDocuments {
    SetupDocuments {
        version: SETUP_DOCUMENTS_VERSION,
        configuration: empty_documents(),
        global_values: BTreeMap::new(),
        clip_hotkeys: Vec::new(),
        tts: TtsDocument {
            pipeline: TtsPipelineSettings::default(),
            filter_rules: Vec::new(),
        },
        voices: VoicesDocument {
            aliases: Vec::new(),
            strategy: AssignmentStrategy::default(),
            ignore_profile: IgnoreProfile::default(),
        },
        settings: BTreeMap::new(),
    }
}

fn setup_carrying(settings: &[(&str, &str)]) -> SetupDocuments {
    SetupDocuments {
        settings: settings
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        ..empty_setup()
    }
}

fn setup_of(configuration: PackDocuments) -> SetupDocuments {
    SetupDocuments {
        configuration,
        ..empty_setup()
    }
}

fn manifest(contents: Vec<ContentEntry>) -> Vec<u8> {
    serde_json::to_vec(&SetupManifest {
        format_version: BUNDLE_FORMAT_VERSION,
        kind: BundleKind::Setup,
        forge_version: "0.0.0".to_owned(),
        schema_version: EXPECTED_SCHEMA_VERSION,
        created_at: OffsetDateTime::UNIX_EPOCH,
        contents,
    })
    .unwrap()
}

fn bundle(dir: &Path, documents: &SetupDocuments, files: &[(&str, &[u8])]) -> PathBuf {
    let documents_json = serde_json::to_vec(documents).unwrap();
    let mut contents = vec![entry(DOCUMENTS_ENTRY, &documents_json)];
    contents.extend(files.iter().map(|(path, bytes)| entry(path, bytes)));
    let manifest = manifest(contents);
    let mut entries = vec![
        (MANIFEST_ENTRY_NAME, manifest.as_slice()),
        (DOCUMENTS_ENTRY, documents_json.as_slice()),
    ];
    entries.extend_from_slice(files);
    common::write_bundle_file(dir, &entries)
}

fn overlay_carrying(name: &str) -> OverlayDocument {
    common::overlay_carrying("setup-overlay", OVERLAY_FILE, name)
}

const PENDING_IMPORT_MARKER: &str = ".forge-import-pending";
const SETUP_OGG: &[u8] = b"OggS\x00\x02\x00\x00setup sound";
const OVERLAY_BYTES: &[u8] = b"body { color: red; }";
const PAYLOAD_NAME: &str = "payload.css";

fn staging_leftovers(data_dir: &Path) -> usize {
    std::fs::read_dir(setup_staging_root(data_dir))
        .map(|entries| entries.count())
        .unwrap_or(0)
}

fn default_queue_document() -> QueueDocument {
    QueueDocument {
        id: DEFAULT_QUEUE_ID,
        name: "Default".to_owned(),
        description: String::new(),
        concurrency: 1,
    }
}

fn trigger_document(id: TriggerInstanceId) -> TriggerDocument {
    TriggerDocument {
        id,
        kind_id: "twitch.follow".to_owned(),
        name: "follow".to_owned(),
        overrides: Default::default(),
        enabled: true,
        user_defined: true,
        platform_scope: Default::default(),
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::Everyone,
    }
}

fn action_document(
    id: ActionId,
    queue_id: QueueId,
    trigger_ids: Vec<TriggerInstanceId>,
) -> ActionDocument {
    ActionDocument {
        id,
        name: "alert".to_owned(),
        group: None,
        queue_id,
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::Sequential,
        description: None,
        steps: Vec::new(),
        trigger_ids,
    }
}

fn overlay_named(id: &str, display_name: &str) -> OverlayDocument {
    OverlayDocument {
        id: id.to_owned(),
        display_name: display_name.to_owned(),
        files: Vec::new(),
        source_overrides: Vec::new(),
        ..overlay_carrying(PAYLOAD_NAME)
    }
}

fn media_document() -> MediaDocument {
    MediaDocument {
        id: format!("sha256-{}", sha256_hex(SETUP_OGG)),
        label: "ding.ogg".to_owned(),
        format: MediaFormat::Ogg,
        file: MEDIA_FILE.to_owned(),
    }
}

fn local_queue(name: &str) -> Queue {
    Queue {
        id: QueueId::new(),
        name: name.to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::MIN,
    }
}

fn local_action(queue_id: QueueId) -> Action {
    Action {
        id: ActionId::new(),
        name: "alert".to_owned(),
        group: None,
        queue_id,
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::Sequential,
        description: None,
        sub_actions: Vec::new(),
    }
}

fn local_trigger() -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: "twitch.follow".to_owned(),
        name: "follow".to_owned(),
        overrides: TriggerConfig::new(),
        enabled: true,
        user_defined: true,
        platform_scope: Default::default(),
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::Everyone,
    }
}

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_790_000_000 + seconds).unwrap()
}

const SCRIPT_NAME: &str = "greet";
const COUNTER: &str = "counter";
const SCRATCH: &str = "scratch";
const LOCAL_SCRATCH: &str = "local-scratch";
const MAPPED_VIEWER: &str = "aliased-viewer";
const MAPPED_ALIAS: &str = "twitch:aliased-viewer";
const SOURCE_PROVISIONAL_ALIAS: &str = "viewer-a";
const TARGET_PROVISIONAL_ALIAS: &str = "viewer-b";
const BAN_CHANNEL: &str = "channel";
const LATEST_SLOT: &str = "latest_donation";
const HISTORY_LIMIT: usize = 100;

async fn save_script(store: &Store, body: &str) -> ScriptId {
    let id = ScriptId::new();
    ScriptRepo::save(
        store.provider.script_repo().as_ref(),
        ScriptRecord {
            id,
            name: SCRIPT_NAME.to_owned(),
            body: body.to_owned(),
            contract: ScriptContract::default(),
            enabled: true,
            created_at: at(0),
            last_modified: at(0),
        },
    )
    .await
    .unwrap();
    id
}

async fn live_script(store: &Store) -> Option<ScriptId> {
    ScriptRepo::get_by_name(store.provider.script_repo().as_ref(), SCRIPT_NAME)
        .await
        .unwrap()
        .map(|script| script.id)
}

async fn archived_scripts(store: &Store) -> Vec<ScriptId> {
    store
        .provider
        .script_repo()
        .list_archived_scripts()
        .await
        .unwrap()
        .into_iter()
        .map(|script| script.id)
        .collect()
}

async fn create_overlay_with_file(store: &Store, name: &str, file: &str) -> OverlayId {
    let overlays = store.provider.overlay_repo();
    let mut overlay = overlays.create(name, "overlay.alert", 1).await.unwrap();
    overlay.source_overrides = vec![file.to_owned()];
    overlays.save(&overlay).await.unwrap();
    let directory = store.overlay_root().join(overlay.id.as_str());
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(file), OVERLAY_BYTES).unwrap();
    overlay.id
}

fn voice_alias(key: &str, voice: &str) -> VoiceAlias {
    VoiceAlias {
        id: AliasId::generate(),
        alias_key: key.to_owned(),
        viewer_name: format!("{key} name"),
        engine_id: EngineId("piper".to_owned()),
        voice_id: VoiceId(voice.to_owned()),
        pitch_semitones: Some(1.5),
        rate_multiplier: None,
        state: AliasState::Active,
    }
}

async fn sight_mapped_viewer(store: &Store) {
    store
        .provider
        .viewer_repo()
        .record_messages(&[ViewerMessage {
            platform: PlatformId::Twitch,
            viewer_id: MAPPED_VIEWER.to_owned(),
            username: MAPPED_VIEWER.to_owned(),
        }])
        .await
        .unwrap();
}

async fn alias_keys(store: &Store) -> BTreeSet<String> {
    store
        .provider
        .voice_alias_repo()
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|alias| alias.alias_key)
        .collect()
}

struct Source {
    store: Store,
    queue: Queue,
    script: ScriptId,
}

async fn seeded_source() -> Source {
    let store = Store::open().await;
    let p = store.provider.as_ref();
    let queue = local_queue("Source alerts");
    p.queue_repo().save(&queue).await.unwrap();
    let script = save_script(&store, "source body").await;
    p.globals_repo()
        .set(COUNTER, Variant::Int(42), true)
        .await
        .unwrap();
    p.globals_repo()
        .set(SCRATCH, Variant::String("tmp".to_owned()), false)
        .await
        .unwrap();
    let action = local_action(queue.id);
    let trigger = local_trigger();
    let triggers = p.trigger_instance_repo();
    p.action_repo().save(&action).await.unwrap();
    triggers.save(&trigger).await.unwrap();
    triggers.link_action(action.id, trigger.id).await.unwrap();
    create_overlay_with_file(&store, "Source overlay", "source.css").await;
    sight_mapped_viewer(&store).await;
    let voices = p.voice_alias_repo();
    voices
        .upsert(&voice_alias(MAPPED_ALIAS, "en_US-amy"))
        .await
        .unwrap();
    voices
        .upsert(&voice_alias(SOURCE_PROVISIONAL_ALIAS, "en_US-joe"))
        .await
        .unwrap();
    Source {
        store,
        queue,
        script,
    }
}

struct Target {
    store: Store,
    queue: QueueId,
    live_action: ActionId,
    archived_action: ActionId,
    overlay: OverlayId,
}

async fn seeded_target() -> Target {
    let store = Store::open().await;
    let p = store.provider.as_ref();
    let queue = local_queue("Target alerts");
    p.queue_repo().save(&queue).await.unwrap();
    let actions = p.action_repo();
    let live = local_action(queue.id);
    actions.save(&live).await.unwrap();
    let archived = local_action(queue.id);
    actions.save(&archived).await.unwrap();
    assert!(actions.archive(archived.id).await.unwrap());
    save_script(&store, "target body").await;
    p.globals_repo()
        .set(LOCAL_SCRATCH, Variant::Int(1), false)
        .await
        .unwrap();
    let overlay = create_overlay_with_file(&store, "Target only", "target.css").await;
    sight_mapped_viewer(&store).await;
    p.voice_alias_repo()
        .upsert(&voice_alias(TARGET_PROVISIONAL_ALIAS, "en_GB-alan"))
        .await
        .unwrap();
    Target {
        store,
        queue: queue.id,
        live_action: live.id,
        archived_action: archived.id,
        overlay,
    }
}

struct Migration {
    source: Source,
    target: Target,
    bundle: PathBuf,
}

async fn migration() -> Migration {
    let source = seeded_source().await;
    let bundle = source.store.export().await;
    Migration {
        source,
        target: seeded_target().await,
        bundle,
    }
}

impl Migration {
    async fn import(&self) -> Result<SetupImportOutcome, TransferError> {
        self.target.store.import(self.bundle.clone()).await
    }

    async fn import_blocked(&self) -> Result<SetupImportOutcome, TransferError> {
        let blocked = self.target.store.blocked_overlay_root();
        self.target
            .store
            .import_with(self.bundle.clone(), blocked, &[])
            .await
    }
}

#[derive(Debug, PartialEq)]
struct Configuration {
    actions: Vec<Action>,
    archived_actions: Vec<ActionId>,
    triggers: Vec<TriggerInstance>,
    queues: Vec<Queue>,
    scripts: Vec<(ScriptId, String, String)>,
    archived_scripts: Vec<ScriptId>,
    globals: Vec<(String, Variant, bool)>,
    overlays: Vec<String>,
    overlay_files: common::Tree,
    voice_aliases: BTreeSet<String>,
}

async fn configuration_of(store: &Store) -> Configuration {
    let p = store.provider.as_ref();
    let mut actions = p.action_repo().list().await.unwrap();
    actions.sort_by_key(|action| action.id);
    let mut archived_actions: Vec<ActionId> = p
        .action_repo()
        .list_archived()
        .await
        .unwrap()
        .into_iter()
        .map(|action| action.id)
        .collect();
    archived_actions.sort();
    let mut triggers = p.trigger_instance_repo().list_all().await.unwrap();
    triggers.sort_by_key(|trigger| trigger.id);
    let mut queues = p.queue_repo().list().await.unwrap();
    queues.sort_by_key(|queue| queue.id);
    let mut scripts: Vec<_> = p
        .script_repo()
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|script| (script.id, script.name, script.body))
        .collect();
    scripts.sort();
    let mut globals: Vec<_> = p
        .globals_repo()
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|global| (global.name, global.value, global.persisted))
        .collect();
    globals.sort_by(|a, b| a.0.cmp(&b.0));
    Configuration {
        actions,
        archived_actions,
        triggers,
        queues,
        scripts,
        archived_scripts: archived_scripts(store).await,
        globals,
        overlays: store.overlay_ids().await,
        overlay_files: files_under(&store.overlay_root()),
        voice_aliases: alias_keys(store).await,
    }
}

fn chat_row(marker: &str) -> UnifiedChatRow {
    UnifiedChatRow {
        id: format!("{marker}-chat"),
        event_id: EventId::new(),
        source: PlatformId::Twitch,
        received_at: at(1),
        author: format!("{marker}-author"),
        author_id: Some(format!("{marker}-author-id")),
        author_color: None,
        body_segments: Vec::new(),
        badges: Vec::new(),
        is_event: false,
        event_detail: None,
        moderation: ModerationMarks::default(),
    }
}

fn donation(marker: &str) -> Donation {
    Donation {
        provider: IntegrationId::new("donatello"),
        donation_id: format!("{marker}-donation"),
        donor: Donor::Named(format!("{marker}-donor")),
        message: Some(format!("{marker}-message")),
        amount: MoneyAmount::from_micros(5_000_000, CurrencyCode::parse("UAH").unwrap()),
        occurred_at: at(2),
        origin: DonationOrigin::Live,
    }
}

fn ban(marker: &str) -> BanLedgerEntry {
    BanLedgerEntry {
        key: BanLedgerKey {
            platform: PlatformId::Kick,
            channel_id: BAN_CHANNEL.to_owned(),
            viewer_id: format!("{marker}-banned"),
        },
        viewer_name: format!("{marker}-banned-name"),
        reason: Some("spam".to_owned()),
        moderator: None,
        banned_at: at(3),
        expires_at: None,
        platform_ban_id: None,
        origin: BanOrigin::IssuedByForge,
    }
}

async fn seed_history(store: &Store, marker: &str) {
    let p = store.provider.as_ref();
    p.credentials_repo()
        .store(
            &CredentialId::new("kick:broadcaster"),
            &format!("{marker}-kick-token"),
        )
        .await
        .unwrap();
    p.event_log_repo()
        .insert_batch(&[Arc::new(Event {
            id: EventId::new(),
            source: EventSource::Twitch,
            kind: "twitch.chat.message".to_owned(),
            timestamp: at(0),
            payload: serde_json::json!({ "marker": format!("{marker}-event") }),
            caused_by: None,
            replay: false,
            causation_depth: 0,
            severity: Default::default(),
            data_origin: Default::default(),
        })])
        .await
        .unwrap();
    p.chat_history_repo()
        .append_batch(std::slice::from_ref(&chat_row(marker)))
        .await
        .unwrap();
    p.viewer_repo()
        .record_messages(&[ViewerMessage {
            platform: PlatformId::Twitch,
            viewer_id: format!("{marker}-viewer"),
            username: format!("{marker}-viewer-name"),
        }])
        .await
        .unwrap();
    p.donation_repo()
        .insert_if_new(&donation(marker), at(2))
        .await
        .unwrap();
    p.ban_ledger_repo()
        .upsert(&ban(marker), at(3))
        .await
        .unwrap();
    p.latest_value_repo()
        .upsert_if_newer(&LatestRecord {
            slot: LATEST_SLOT.to_owned(),
            platform: "twitch".to_owned(),
            payload: serde_json::json!({ "who": format!("{marker}-latest") }),
            occurred_at: at(4),
            updated_at: at(4),
        })
        .await
        .unwrap();
}

#[derive(Debug, PartialEq)]
struct History {
    credentials: Vec<(String, Option<String>)>,
    events: serde_json::Value,
    chat: serde_json::Value,
    viewers: Vec<Viewer>,
    donations: Vec<StoredDonation>,
    bans: Vec<BanLedgerEntry>,
    latest: Vec<LatestRecord>,
}

async fn history_of(store: &Store) -> History {
    let p = store.provider.as_ref();
    let mut credentials = Vec::new();
    let mut ids = p.credentials_repo().list_ids().await.unwrap();
    ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    for id in ids {
        credentials.push((
            id.as_str().to_owned(),
            p.credentials_repo().load(&id).await.unwrap(),
        ));
    }
    History {
        credentials,
        events: serde_json::to_value(
            p.event_log_repo()
                .recent_since(HISTORY_LIMIT, None)
                .await
                .unwrap(),
        )
        .unwrap(),
        chat: serde_json::to_value(
            p.chat_history_repo()
                .list_recent(HISTORY_LIMIT)
                .await
                .unwrap(),
        )
        .unwrap(),
        viewers: p.viewer_repo().list().await.unwrap(),
        donations: p.donation_repo().list_recent(HISTORY_LIMIT).await.unwrap(),
        bans: p
            .ban_ledger_repo()
            .list_active(PlatformId::Kick, BAN_CHANNEL, at(10), HISTORY_LIMIT)
            .await
            .unwrap(),
        latest: p.latest_value_repo().list_slot(LATEST_SLOT).await.unwrap(),
    }
}

fn without_voice_strategy(mut rows: StoredRows) -> StoredRows {
    rows.remove(core_settings::VOICE_ASSIGNMENT_STRATEGY.name());
    rows
}

fn without_voice_strategy_value(mut settings: Settings) -> Settings {
    settings.remove(core_settings::VOICE_ASSIGNMENT_STRATEGY.name());
    settings
}

mod stage {
    use super::*;

    #[tokio::test]
    async fn refuses_entry_climbing_out_of_setup() {
        let store = Store::open().await;
        let climbing = format!("setup/overlays/0/../../../{ESCAPE_NAME}");
        let path = bundle(store.data_dir(), &empty_setup(), &[(&climbing, b"x")]);

        let refused = stage_setup(path, store.data_dir().to_path_buf()).await;

        assert!(
            matches!(refused, Err(TransferError::UnsafeEntry { .. })),
            "{refused:?}"
        );
        assert!(!file_named_anywhere(store.data_dir(), ESCAPE_NAME));
        assert_eq!(staging_leftovers(store.data_dir()), 0);
    }

    fn newer_setup_format() -> SetupDocuments {
        SetupDocuments {
            version: SETUP_DOCUMENTS_VERSION + 1,
            ..empty_setup()
        }
    }

    fn newer_configuration_format() -> SetupDocuments {
        setup_of(PackDocuments {
            version: PACK_DOCUMENTS_VERSION + 1,
            ..empty_documents()
        })
    }

    #[rstest]
    #[case::setup_format(newer_setup_format(), SETUP_DOCUMENTS_VERSION)]
    #[case::nested_configuration_format(newer_configuration_format(), PACK_DOCUMENTS_VERSION)]
    #[tokio::test]
    async fn refuses_newer_documents(#[case] documents: SetupDocuments, #[case] supported: u32) {
        let dir = tempfile::tempdir().unwrap();
        let path = bundle(dir.path(), &documents, &[]);

        let refused = stage_setup(path, dir.path().to_path_buf()).await;

        assert!(
            matches!(
                &refused,
                Err(TransferError::NewerSetupDocuments { found, supported: s })
                    if *found == supported + 1 && *s == supported
            ),
            "{refused:?}"
        );
        assert_eq!(staging_leftovers(dir.path()), 0);
    }
}

mod kind_mismatch {
    use super::*;

    #[tokio::test]
    async fn refuses_setup_bundle_as_full_restore() {
        let dir = tempfile::tempdir().unwrap();
        let path = bundle(dir.path(), &empty_setup(), &[]);

        let restore = stage_full_restore(StageRequest {
            bundle: path,
            data_dir: dir.path().to_path_buf(),
            passphrase: None,
            database_schema: Arc::new(SqliteDatabaseFileSchema),
        })
        .await;

        assert!(
            matches!(
                restore,
                Err(TransferError::KindMismatch {
                    expected: BundleKind::Full,
                    found: BundleKind::Setup
                })
            ),
            "{restore:?}"
        );
    }

    #[tokio::test]
    async fn refuses_setup_bundle_as_pack() {
        let dir = tempfile::tempdir().unwrap();
        let path = bundle(dir.path(), &empty_setup(), &[]);

        let pack = stage_pack(path, dir.path().to_path_buf()).await;

        assert!(
            matches!(
                pack,
                Err(TransferError::KindMismatch {
                    expected: BundleKind::Pack,
                    found: BundleKind::Setup
                })
            ),
            "{pack:?}"
        );
    }
}

mod import {
    use super::*;

    #[tokio::test]
    async fn refuses_escaping_overlay_file_name() {
        let store = Store::open().await;
        let documents = setup_of(PackDocuments {
            overlays: vec![overlay_carrying(&format!("../{ESCAPE_NAME}"))],
            ..empty_documents()
        });
        let path = bundle(store.data_dir(), &documents, &[(OVERLAY_FILE, b"x")]);

        let refused = store.import(path).await;

        assert!(
            matches!(refused, Err(TransferError::UnsafeEntry { .. })),
            "{refused:?}"
        );
        assert!(store.overlay_ids().await.is_empty());
        assert!(!file_named_anywhere(store.data_dir(), ESCAPE_NAME));
    }

    #[tokio::test]
    async fn trims_pre_setup_copies_to_kept_count() {
        let store = Store::open().await;
        store
            .set(&[
                (core_settings::SAFETY_COPIES_MODE.name(), "keep_newest"),
                (core_settings::SAFETY_COPIES_KEEP_NEWEST.name(), "1"),
            ])
            .await;
        let backups = backups_dir(store.data_dir());
        std::fs::create_dir_all(&backups).unwrap();
        let older = backups.join("forge-pre-setup-20200101-000000Z-old001.tar.gz");
        std::fs::write(&older, b"older safety copy").unwrap();
        let path = bundle(store.data_dir(), &empty_setup(), &[]);

        store.import(path).await.unwrap();

        let pre_setup: Vec<String> = std::fs::read_dir(&backups)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("forge-pre-setup-"))
            .collect();
        assert_eq!(
            (pre_setup.len(), older.exists()),
            (1, false),
            "{pre_setup:?}"
        );
    }

    #[tokio::test]
    async fn writes_nothing_without_snapshot_when_overlay_invalid() {
        let store = Store::open().await;
        store
            .set(&[(core_settings::THEME.name(), "local-theme")])
            .await;
        let before = store.settings().await;
        let mut documents = setup_carrying(&[(core_settings::THEME.name(), PORTABLE_THEME)]);
        documents.configuration.overlays = vec![OverlayDocument {
            config: [("margin_top".to_owned(), Variant::String("wide".to_owned()))].into(),
            files: Vec::new(),
            source_overrides: Vec::new(),
            ..overlay_carrying("unused.css")
        }];
        let path = bundle(store.data_dir(), &documents, &[]);

        let refused = store.import(path).await;

        assert!(
            matches!(refused, Err(TransferError::InvalidOverlayConfig { .. })),
            "{refused:?}"
        );
        assert_eq!(
            (
                store.settings().await,
                store.overlay_ids().await.len(),
                store.snapshot_count().await
            ),
            (before, 0, 0)
        );
    }

    #[tokio::test]
    async fn bumps_catalog_revision_once() {
        let store = Store::open().await;
        let trigger = TriggerInstanceId::new();
        let documents = setup_of(PackDocuments {
            queues: vec![default_queue_document()],
            triggers: vec![trigger_document(trigger)],
            actions: vec![action_document(
                ActionId::new(),
                DEFAULT_QUEUE_ID,
                vec![trigger],
            )],
            ..empty_documents()
        });
        let path = bundle(store.data_dir(), &documents, &[]);
        let revision = store.provider.catalog_revision();
        let before = revision.current();

        store.import(path).await.unwrap();

        assert_eq!(revision.current(), before + 1);
    }

    #[tokio::test]
    async fn keeps_overlay_folder_without_pending_marker() {
        let store = Store::open().await;
        let documents = setup_of(PackDocuments {
            overlays: vec![overlay_carrying(PAYLOAD_NAME)],
            ..empty_documents()
        });
        let path = bundle(
            store.data_dir(),
            &documents,
            &[(OVERLAY_FILE, OVERLAY_BYTES)],
        );

        store.import(path).await.unwrap();

        let overlays = store.overlay_root();
        assert!(file_named_anywhere(&overlays, PAYLOAD_NAME));
        assert!(!file_named_anywhere(&overlays, PENDING_IMPORT_MARKER));
    }

    #[tokio::test]
    async fn gives_same_named_overlays_distinct_ids() {
        let store = Store::open().await;
        let documents = setup_of(PackDocuments {
            overlays: vec![
                overlay_named("first", "Twin"),
                overlay_named("second", "Twin"),
            ],
            ..empty_documents()
        });
        let path = bundle(store.data_dir(), &documents, &[]);

        store.import(path).await.unwrap();

        assert_eq!(store.overlay_ids().await, ["twin", "twin-2"]);
    }

    #[tokio::test]
    async fn rewrites_send_step_show_image_to_landed_blob() {
        const SETUP_OVERLAY: &str = "setup-overlay";
        const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dwave";
        let store = Store::open().await;
        let declared = format!("sha256-{}", sha256_hex(b"bytes the setup does not carry"));
        let landed = format!("sha256-{}", sha256_hex(PNG));
        let action_id = ActionId::new();
        let mut action = action_document(action_id, DEFAULT_QUEUE_ID, Vec::new());
        action.steps = vec![StepDocument {
            kind_id: SEND_STEP.to_owned(),
            config: [
                (SEND_TARGET_KEY, SETUP_OVERLAY.to_owned()),
                (SHOW_IMAGE, format!("image:{declared}")),
            ]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), Variant::String(value)))
            .collect(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }];
        let documents = setup_of(PackDocuments {
            queues: vec![default_queue_document()],
            overlays: vec![overlay_named(SETUP_OVERLAY, "Setup overlay")],
            media: vec![MediaDocument {
                id: declared,
                label: "wave.png".to_owned(),
                format: MediaFormat::Png,
                file: MEDIA_FILE.to_owned(),
            }],
            actions: vec![action],
            ..empty_documents()
        });
        let path = bundle(store.data_dir(), &documents, &[(MEDIA_FILE, PNG)]);

        store.import(path).await.unwrap();

        let stored = store
            .provider
            .action_repo()
            .get(action_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stored.sub_actions[0].config.get(SHOW_IMAGE),
            Some(&Variant::String(format!("image:{landed}")))
        );
    }
}

mod settings {
    use super::*;

    fn mixed_admission_documents() -> SetupDocuments {
        setup_carrying(&[
            (core_settings::THEME.name(), PORTABLE_THEME),
            (OWNER_PORTABLE.key.name(), "maybe"),
            (ENGINE_PARAMS_PIPER, "{\"speed\":1.2}"),
        ])
    }

    #[tokio::test]
    async fn writes_only_portable_declared_settings() {
        let store = Store::open().await;
        let local = [
            (
                core_settings::AUDIO_OUTPUT_DEVICE_ID.name(),
                "local-speakers",
            ),
            (OWNER_MACHINE_LOCAL.key.name(), "/home/local/owner"),
            (
                core_settings::BACKUP_SCHEDULE_KEY.name(),
                "local-schedule-key",
            ),
        ];
        store.set(&local).await;
        let path = bundle(
            store.data_dir(),
            &setup_carrying(&[
                (
                    core_settings::AUDIO_OUTPUT_DEVICE_ID.name(),
                    "foreign-speakers",
                ),
                (
                    core_settings::AUDIO_VOICE_GATE_INPUT_DEVICE_ID.name(),
                    "foreign-mic",
                ),
                (OWNER_MACHINE_LOCAL.key.name(), "/etc"),
                (
                    core_settings::BACKUP_SCHEDULE_KEY.name(),
                    "foreign-schedule-key",
                ),
                (
                    core_settings::VOICE_ASSIGNMENT_STRATEGY.name(),
                    "\"Random\"",
                ),
                (UNCLASSIFIED_KEY, "foreign-note"),
                (core_settings::THEME.name(), PORTABLE_THEME),
                (OWNER_PORTABLE.key.name(), "true"),
            ]),
            &[],
        );

        store.import(path).await.unwrap();

        let mut expected: Settings = local
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        expected.insert(
            core_settings::THEME.name().to_owned(),
            PORTABLE_THEME.to_owned(),
        );
        expected.insert(OWNER_PORTABLE.key.name().to_owned(), "true".to_owned());
        assert_eq!(
            without_voice_strategy_value(store.settings().await),
            expected
        );
    }

    #[tokio::test]
    async fn reports_skipped_setting_with_admission_reason() {
        let store = Store::open().await;
        let path = bundle(store.data_dir(), &mixed_admission_documents(), &[]);

        let outcome = store.import(path).await.unwrap();

        let skipped: BTreeMap<String, SettingSkip> = outcome
            .skipped_settings
            .into_iter()
            .map(|SkippedSetting { key, reason }| (key, reason))
            .collect();
        let expected: BTreeMap<String, SettingSkip> = [(
            OWNER_PORTABLE.key.name().to_owned(),
            SettingSkip::Undecodable,
        )]
        .into();
        assert_eq!(skipped, expected);
    }

    #[tokio::test]
    async fn writes_admitted_settings_despite_refused_ones() {
        let store = Store::open().await;
        let path = bundle(store.data_dir(), &mixed_admission_documents(), &[]);

        store.import(path).await.unwrap();

        let expected: Settings = [
            (
                core_settings::THEME.name().to_owned(),
                PORTABLE_THEME.to_owned(),
            ),
            (ENGINE_PARAMS_PIPER.to_owned(), "{\"speed\":1.2}".to_owned()),
        ]
        .into();
        assert_eq!(
            without_voice_strategy_value(store.settings().await),
            expected
        );
    }

    #[tokio::test]
    async fn keeps_local_row_when_bundle_value_undecodable() {
        let store = Store::open().await;
        store
            .seed(OWNER_PORTABLE.key.name(), "true", Some(PORTABLE_VERBATIM))
            .await;
        let path = bundle(
            store.data_dir(),
            &setup_carrying(&[(OWNER_PORTABLE.key.name(), "maybe")]),
            &[],
        );

        store.import(path).await.unwrap();

        assert_eq!(
            store.stored_rows().await.get(OWNER_PORTABLE.key.name()),
            Some(&("true".to_owned(), PORTABLE_VERBATIM))
        );
    }

    #[rstest]
    #[case::core_setting(core_settings::THEME.name(), PORTABLE_THEME)]
    #[case::owner_setting(OWNER_PORTABLE.key.name(), "true")]
    #[tokio::test]
    async fn stores_declared_classes_over_legacy_row(#[case] key: &str, #[case] value: &str) {
        let store = Store::open().await;
        store.seed(key, "legacy", None).await;
        let path = bundle(store.data_dir(), &setup_carrying(&[(key, value)]), &[]);

        store.import(path).await.unwrap();

        assert_eq!(
            store.stored_rows().await.get(key),
            Some(&(value.to_owned(), PORTABLE_VERBATIM))
        );
    }
}

mod replace {
    use super::*;

    #[tokio::test]
    async fn removes_local_queues_absent_from_setup() {
        let store = Store::open().await;
        let local = local_queue("Alerts");
        store.provider.queue_repo().save(&local).await.unwrap();
        let path = bundle(store.data_dir(), &empty_setup(), &[]);

        store.import(path).await.unwrap();

        assert!(!store.queue_ids().await.contains(&local.id));
    }

    #[tokio::test]
    async fn keeps_default_queue() {
        let store = Store::open().await;
        let path = bundle(store.data_dir(), &empty_setup(), &[]);

        store.import(path).await.unwrap();

        assert_eq!(store.queue_ids().await, vec![DEFAULT_QUEUE_ID]);
    }

    async fn rows_after_empty_import_over_portable_and_machine_local() -> StoredRows {
        let store = Store::open().await;
        store
            .seed(
                core_settings::ACCENT.name(),
                "local-accent",
                Some(PORTABLE_VERBATIM),
            )
            .await;
        store
            .seed(
                core_settings::AUDIO_OUTPUT_DEVICE_ID.name(),
                "local-speakers",
                Some(MACHINE_LOCAL_WITHHELD),
            )
            .await;
        let path = bundle(store.data_dir(), &empty_setup(), &[]);
        store.import(path).await.unwrap();
        store.stored_rows().await
    }

    #[tokio::test]
    async fn removes_portable_row_absent_from_bundle() {
        let rows = rows_after_empty_import_over_portable_and_machine_local().await;

        assert!(!rows.contains_key(core_settings::ACCENT.name()));
    }

    #[tokio::test]
    async fn keeps_machine_local_row() {
        let rows = rows_after_empty_import_over_portable_and_machine_local().await;

        assert_eq!(
            rows.get(core_settings::AUDIO_OUTPUT_DEVICE_ID.name()),
            Some(&("local-speakers".to_owned(), MACHINE_LOCAL_WITHHELD))
        );
    }

    #[tokio::test]
    async fn keeps_classless_legacy_row() {
        let store = Store::open().await;
        store
            .seed(core_settings::ACCENT.name(), "legacy-accent", None)
            .await;
        let path = bundle(store.data_dir(), &empty_setup(), &[]);

        store.import(path).await.unwrap();

        assert_eq!(
            store.stored_rows().await.get(core_settings::ACCENT.name()),
            Some(&("legacy-accent".to_owned(), MACHINE_LOCAL_WITHHELD))
        );
    }

    #[tokio::test]
    async fn clears_local_action_links_to_archived_trigger() {
        let store = Store::open().await;
        let action = local_action(DEFAULT_QUEUE_ID);
        let trigger = local_trigger();
        let triggers = store.provider.trigger_instance_repo();
        store.provider.action_repo().save(&action).await.unwrap();
        triggers.save(&trigger).await.unwrap();
        triggers.link_action(action.id, trigger.id).await.unwrap();
        assert!(triggers.archive(trigger.id).await.unwrap());
        let documents = setup_of(PackDocuments {
            queues: vec![default_queue_document()],
            triggers: vec![trigger_document(trigger.id)],
            actions: vec![action_document(action.id, DEFAULT_QUEUE_ID, Vec::new())],
            ..empty_documents()
        });
        let path = bundle(store.data_dir(), &documents, &[]);

        store.import(path).await.unwrap();

        assert_eq!(triggers.list_for_action(action.id).await.unwrap(), []);
        assert_eq!(triggers.actions_using(trigger.id).await.unwrap(), []);
    }

    #[rstest]
    #[case::live(|target: &Target| target.live_action)]
    #[case::archived(|target: &Target| target.archived_action)]
    #[tokio::test]
    async fn removes_local_action(#[case] pick: fn(&Target) -> ActionId) {
        let m = migration().await;
        let id = pick(&m.target);

        m.import().await.unwrap();

        let actions = m.target.store.provider.action_repo();
        assert_eq!(actions.get(id).await.unwrap(), None);
        assert!(!actions.restore(id).await.unwrap());
    }

    #[tokio::test]
    async fn removes_local_overlay_row() {
        let m = migration().await;

        m.import().await.unwrap();

        assert!(
            !m.target
                .store
                .overlay_ids()
                .await
                .contains(&m.target.overlay.as_str().to_owned())
        );
    }

    #[tokio::test]
    async fn removes_local_overlay_folder() {
        let m = migration().await;

        m.import().await.unwrap();

        assert!(
            !m.target
                .store
                .overlay_root()
                .join(m.target.overlay.as_str())
                .exists()
        );
    }

    #[tokio::test]
    async fn keeps_local_provisional_voice_aliases() {
        let m = migration().await;

        m.import().await.unwrap();

        assert_eq!(
            alias_keys(&m.target.store).await,
            BTreeSet::from([MAPPED_ALIAS.to_owned(), TARGET_PROVISIONAL_ALIAS.to_owned()])
        );
    }

    #[tokio::test]
    async fn writes_carried_global_value() {
        let m = migration().await;

        m.import().await.unwrap();

        assert_eq!(
            m.target
                .store
                .provider
                .globals_repo()
                .get(COUNTER)
                .await
                .unwrap(),
            Some(Variant::Int(42))
        );
    }

    #[tokio::test]
    async fn keeps_local_unpersisted_global() {
        let m = migration().await;

        m.import().await.unwrap();

        assert_eq!(
            m.target
                .store
                .provider
                .globals_repo()
                .get(LOCAL_SCRATCH)
                .await
                .unwrap(),
            Some(Variant::Int(1))
        );
    }

    #[tokio::test]
    async fn replaces_archived_same_named_script() {
        let m = migration().await;
        let archived = live_script(&m.target.store).await.unwrap();
        assert!(
            m.target
                .store
                .provider
                .script_repo()
                .archive_script(archived)
                .await
                .unwrap()
        );

        m.import().await.unwrap();

        assert_eq!(
            (
                live_script(&m.target.store).await,
                archived_scripts(&m.target.store).await
            ),
            (Some(m.source.script), Vec::new())
        );
    }

    #[tokio::test]
    async fn leaves_history_untouched() {
        let m = migration().await;
        seed_history(&m.target.store, "target").await;
        let before = history_of(&m.target.store).await;

        m.import().await.unwrap();

        assert_eq!(history_of(&m.target.store).await, before);
    }
}

mod export {
    use super::*;

    #[tokio::test]
    async fn carries_only_rows_stored_portable() {
        let store = Store::open().await;
        store
            .seed(
                core_settings::THEME.name(),
                "stored-portable",
                Some(PORTABLE_VERBATIM),
            )
            .await;
        store
            .seed(
                UNCLASSIFIED_KEY,
                "stored-portable-note",
                Some(PORTABLE_PRESENCE),
            )
            .await;
        store
            .seed(core_settings::ACCENT.name(), "legacy-classless", None)
            .await;
        store
            .seed(
                core_settings::AUDIO_OUTPUT_DEVICE_ID.name(),
                "local-speakers",
                Some(MACHINE_LOCAL_WITHHELD),
            )
            .await;
        let written = store.export().await;

        let staged = stage_setup(written, store.data_dir().to_path_buf())
            .await
            .unwrap();

        let seeded = [
            core_settings::THEME.name(),
            UNCLASSIFIED_KEY,
            core_settings::ACCENT.name(),
            core_settings::AUDIO_OUTPUT_DEVICE_ID.name(),
        ];
        let carried: Settings = staged
            .documents()
            .settings
            .iter()
            .filter(|(name, _)| seeded.contains(&name.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert_eq!(
            carried,
            [
                (
                    core_settings::THEME.name().to_owned(),
                    "stored-portable".to_owned()
                ),
                (
                    UNCLASSIFIED_KEY.to_owned(),
                    "stored-portable-note".to_owned()
                ),
            ]
            .into()
        );
    }

    #[tokio::test]
    async fn carries_only_mapped_voice_aliases() {
        let source = seeded_source().await;
        let written = source.store.export().await;

        let staged = stage_setup(written, source.store.data_dir().to_path_buf())
            .await
            .unwrap();

        let carried: Vec<&str> = staged
            .documents()
            .voices
            .aliases
            .iter()
            .map(|alias| alias.alias_key.as_str())
            .collect();
        assert_eq!(carried, [MAPPED_ALIAS]);
    }

    #[tokio::test]
    async fn carries_only_persisted_globals() {
        let source = seeded_source().await;
        let written = source.store.export().await;

        let staged = stage_setup(written, source.store.data_dir().to_path_buf())
            .await
            .unwrap();

        let documents = staged.documents();
        let carried: BTreeSet<&str> = documents
            .configuration
            .globals
            .iter()
            .map(|global| global.name.as_str())
            .chain(documents.global_values.keys().map(String::as_str))
            .collect();
        assert_eq!(carried, BTreeSet::from([COUNTER]));
    }
}

mod rollback {
    use super::*;

    async fn failed_import_over_replaced_and_added_rows() -> (StoredRows, StoredRows) {
        let store = Store::open().await;
        store
            .seed(
                core_settings::THEME.name(),
                "local-theme",
                Some(PORTABLE_PRESENCE),
            )
            .await;
        store
            .seed(
                core_settings::ACCENT.name(),
                "local-accent",
                Some(PORTABLE_VERBATIM),
            )
            .await;
        let blocked = local_queue("Blocked");
        store.provider.queue_repo().save(&blocked).await.unwrap();
        store.refuse("DELETE", "queues").await;
        let before = store.stored_rows().await;
        let path = bundle(
            store.data_dir(),
            &setup_carrying(&[
                (core_settings::THEME.name(), PORTABLE_THEME),
                (OWNER_PORTABLE.key.name(), "true"),
            ]),
            &[],
        );

        let failed = store.import(path).await;

        assert!(failed.is_err(), "{failed:?}");
        (before, without_voice_strategy(store.stored_rows().await))
    }

    #[tokio::test]
    async fn restores_replaced_rows_with_classes() {
        let (before, after) = failed_import_over_replaced_and_added_rows().await;

        assert_eq!(
            after.get(core_settings::THEME.name()),
            before.get(core_settings::THEME.name())
        );
    }

    #[tokio::test]
    async fn removes_added_rows() {
        let (_, after) = failed_import_over_replaced_and_added_rows().await;

        assert!(!after.contains_key(OWNER_PORTABLE.key.name()));
    }

    #[tokio::test]
    async fn restores_already_removed_overlay() {
        let store = Store::open().await;
        let overlays = store.provider.overlay_repo();
        let removed_first = overlays
            .create("Alpha overlay", "overlay.chat", 1)
            .await
            .unwrap();
        let refused = overlays
            .create("Beta overlay", "overlay.chat", 1)
            .await
            .unwrap();
        assert!(removed_first.id.as_str() < refused.id.as_str());
        let mut connection = store.side_connection().await;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE TRIGGER refuse_overlay_delete BEFORE DELETE ON overlays \
             WHEN OLD.id = '{}' BEGIN SELECT RAISE(ABORT, 'overlay delete refused'); END",
            refused.id.as_str()
        )))
        .execute(&mut connection)
        .await
        .unwrap();
        let path = bundle(store.data_dir(), &empty_setup(), &[]);

        let failed = store.import(path).await;

        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(
            store.overlay_ids().await,
            vec![
                removed_first.id.as_str().to_owned(),
                refused.id.as_str().to_owned()
            ]
        );
    }

    async fn failed_import_placing_overlay_and_media() -> Store {
        let store = Store::open().await;
        store.refuse("INSERT", "overlays").await;
        let documents = setup_of(PackDocuments {
            overlays: vec![overlay_carrying(PAYLOAD_NAME)],
            media: vec![media_document()],
            ..empty_documents()
        });
        let path = bundle(
            store.data_dir(),
            &documents,
            &[(MEDIA_FILE, SETUP_OGG), (OVERLAY_FILE, OVERLAY_BYTES)],
        );

        let failed = store.import(path).await;

        assert!(
            matches!(&failed, Err(e) if !matches!(e, TransferError::SetupRollbackIncomplete { .. })),
            "{failed:?}"
        );
        store
    }

    #[tokio::test]
    async fn removes_placed_overlay_folder() {
        let store = failed_import_placing_overlay_and_media().await;

        let leftovers = std::fs::read_dir(store.overlay_root())
            .map(Iterator::count)
            .unwrap_or(0);
        assert_eq!(leftovers, 0);
    }

    #[tokio::test]
    async fn removes_placed_media() {
        let store = failed_import_placing_overlay_and_media().await;

        assert_eq!(store.provider.media_repo().list().await.unwrap(), []);
    }

    async fn local_overlay_with_file(store: &Store, file: &str) -> (OverlayId, PathBuf) {
        let local = store
            .provider
            .overlay_repo()
            .create("Escaper", "overlay.alert", 1)
            .await
            .unwrap();
        let directory = store.overlay_root().join(local.id.as_str());
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(file), b"local bytes").unwrap();
        (local.id, directory)
    }

    async fn failed_update_of_local_overlay(store: &Store, local: &OverlayId) {
        store.refuse("UPDATE", "overlays").await;
        let documents = setup_of(PackDocuments {
            overlays: vec![OverlayDocument {
                id: local.as_str().to_owned(),
                ..overlay_carrying(PAYLOAD_NAME)
            }],
            ..empty_documents()
        });
        let path = bundle(
            store.data_dir(),
            &documents,
            &[(OVERLAY_FILE, OVERLAY_BYTES)],
        );

        let failed = store.import(path).await;

        assert!(failed.is_err(), "{failed:?}");
    }

    #[tokio::test]
    async fn puts_back_replaced_overlay_file() {
        let store = Store::open().await;
        let (local, directory) = local_overlay_with_file(&store, PAYLOAD_NAME).await;

        failed_update_of_local_overlay(&store, &local).await;

        assert_eq!(
            std::fs::read(directory.join(PAYLOAD_NAME)).unwrap(),
            b"local bytes"
        );
    }

    #[tokio::test]
    async fn never_marks_existing_overlay_folder_pending() {
        let store = Store::open().await;
        let (local, directory) = local_overlay_with_file(&store, "local.css").await;

        failed_update_of_local_overlay(&store, &local).await;

        assert!(!directory.join(PENDING_IMPORT_MARKER).exists());
        assert!(directory.join("local.css").exists());
    }

    #[tokio::test]
    async fn keeps_configuration_when_overlay_root_blocked() {
        let m = migration().await;
        let before = configuration_of(&m.target.store).await;

        let failed = m.import_blocked().await;

        assert!(matches!(failed, Err(TransferError::Io(_))), "{failed:?}");
        assert_eq!(configuration_of(&m.target.store).await, before);
    }

    #[tokio::test]
    async fn keeps_archived_action_archived() {
        let m = migration().await;
        let archived = m.target.archived_action;

        let failed = m.import_blocked().await;

        let actions = m.target.store.provider.action_repo();
        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(actions.get(archived).await.unwrap(), None);
        assert!(actions.restore(archived).await.unwrap());
    }

    #[tokio::test]
    async fn keeps_archived_script_archived() {
        let m = migration().await;
        let archived = live_script(&m.target.store).await.unwrap();
        assert!(
            m.target
                .store
                .provider
                .script_repo()
                .archive_script(archived)
                .await
                .unwrap()
        );

        let failed = m.import_blocked().await;

        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(
            (
                live_script(&m.target.store).await,
                archived_scripts(&m.target.store).await
            ),
            (None, vec![archived])
        );
    }
}

mod snapshot {
    use super::*;

    #[tokio::test]
    async fn stages_as_full_restore() {
        let m = migration().await;

        let outcome = m.import().await.unwrap();

        let staged = stage_full_restore(StageRequest {
            bundle: outcome.safety_snapshot,
            data_dir: m.target.store.data_dir().to_path_buf(),
            passphrase: None,
            database_schema: Arc::new(SqliteDatabaseFileSchema),
        })
        .await;
        assert!(staged.is_ok(), "{staged:?}");
    }
}

mod outcome {
    use super::*;

    #[tokio::test]
    async fn reports_queue_swap() {
        let m = migration().await;

        let outcome = m.import().await.unwrap();

        assert_eq!(
            outcome.queues,
            SetupQueueChanges {
                added: vec![m.source.queue.clone()],
                changed: Vec::new(),
                removed: vec![m.target.queue],
            }
        );
    }

    #[tokio::test]
    async fn refreshes_every_live_part_when_setup_replaces_each() {
        let m = migration().await;

        let outcome = m.import().await.unwrap();

        assert_eq!(
            outcome.refresh,
            BTreeSet::from([
                SetupLivePart::Queues,
                SetupLivePart::Scripts,
                SetupLivePart::Overlays,
                SetupLivePart::Hotkeys,
                SetupLivePart::Tts,
            ])
        );
    }

    #[tokio::test]
    async fn reports_no_queue_change_when_reimporting_own_setup() {
        let source = seeded_source().await;
        let written = source.store.export().await;

        let outcome = source.store.import(written).await.unwrap();

        assert_eq!(outcome.queues, SetupQueueChanges::default());
    }

    #[tokio::test]
    async fn recommends_no_restart_when_reimporting_own_setup() {
        let source = seeded_source().await;
        let written = source.store.export().await;

        let outcome = source.store.import(written).await.unwrap();

        assert!(!outcome.restart_recommended);
    }

    #[tokio::test]
    async fn reports_queue_edited_since_export_as_changed() {
        let source = seeded_source().await;
        let written = source.store.export().await;
        let exported = source.queue.clone();
        source
            .store
            .provider
            .queue_repo()
            .save(&Queue {
                concurrency: exported.concurrency.saturating_add(3),
                ..exported.clone()
            })
            .await
            .unwrap();

        let outcome = source.store.import(written).await.unwrap();

        assert_eq!(
            outcome.queues,
            SetupQueueChanges {
                added: Vec::new(),
                changed: vec![exported],
                removed: Vec::new(),
            }
        );
    }

    #[tokio::test]
    async fn recommends_restart_when_portable_setting_removed() {
        let store = Store::open().await;
        store
            .seed(
                core_settings::ACCENT.name(),
                "local-accent",
                Some(PORTABLE_VERBATIM),
            )
            .await;
        let path = bundle(store.data_dir(), &empty_setup(), &[]);

        let outcome = store.import(path).await.unwrap();

        assert!(outcome.restart_recommended);
    }

    #[rstest]
    #[case::hold_ceiling(HOLD_CEILING.key.name(), "9", &[KEYBOARD_SHORTCUTS, HOLD_CEILING], true)]
    #[case::keyboard_shortcuts(KEYBOARD_SHORTCUTS.key.name(), SHORTCUT_OVERRIDE, &[KEYBOARD_SHORTCUTS, HOLD_CEILING], true)]
    #[case::unrelated_setting(core_settings::THEME.name(), PORTABLE_THEME, &[KEYBOARD_SHORTCUTS, HOLD_CEILING], false)]
    #[case::setting_not_declared(HOLD_CEILING.key.name(), "9", &[KEYBOARD_SHORTCUTS], false)]
    #[case::nothing_declared(HOLD_CEILING.key.name(), "9", &[], false)]
    #[tokio::test]
    async fn refreshes_hotkeys_only_for_changed_declared_setting(
        #[case] key: &str,
        #[case] value: &str,
        #[case] declared: &[SettingSpec],
        #[case] refreshes: bool,
    ) {
        let store = Store::open().await;
        let path = bundle(store.data_dir(), &setup_carrying(&[(key, value)]), &[]);

        let outcome = store
            .import_with(path, store.overlay_root(), declared)
            .await
            .unwrap();

        assert_eq!(outcome.refresh.contains(&SetupLivePart::Hotkeys), refreshes);
    }
}

mod voices {
    use super::*;

    const OLDER_SETUP_DOCUMENTS_VERSION: u32 = 1;
    const ID_KEYED_ALIAS: &str = "twitch:42";

    fn setup_of_version_carrying_alias(version: u32) -> SetupDocuments {
        let mut documents = SetupDocuments {
            version,
            ..empty_setup()
        };
        documents.voices.aliases.push(VoiceAlias {
            id: AliasId::from_string("carried".to_owned()),
            alias_key: ID_KEYED_ALIAS.to_owned(),
            viewer_name: String::new(),
            engine_id: EngineId("piper".to_owned()),
            voice_id: VoiceId("amy".to_owned()),
            pitch_semitones: None,
            rate_multiplier: None,
            state: AliasState::Active,
        });
        documents
    }

    #[rstest]
    #[case::current_format_mapped(SETUP_DOCUMENTS_VERSION, &[ID_KEYED_ALIAS])]
    #[case::older_format_skipped(OLDER_SETUP_DOCUMENTS_VERSION, &[])]
    #[tokio::test]
    async fn maps_id_keyed_aliases_on_install_that_never_saw_viewer(
        #[case] version: u32,
        #[case] mapped: &[&str],
    ) {
        let store = Store::open().await;
        let path = bundle(
            store.data_dir(),
            &setup_of_version_carrying_alias(version),
            &[],
        );

        store.import(path).await.unwrap();

        let portable: Vec<String> = store
            .provider
            .voice_alias_repo()
            .list_portable()
            .await
            .unwrap()
            .into_iter()
            .map(|alias| alias.alias_key)
            .collect();
        assert_eq!(portable, mapped);
    }
}
