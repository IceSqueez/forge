#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::{empty_documents, entry};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_overlay::{
    OverlayConfig, OverlayKindDescriptor, OverlayKindRegistry, delivered_content,
    effective_overlay_config, register_builtin_kinds,
};
use forge_paths::OVERLAYS_DIR_NAME;
use forge_registry::{STEP_CONFIG_KEY, STEP_KIND_KEY, SubActionRegistry, TriggerRegistry};
use forge_speech_types::{AssignmentStrategy, IgnoreProfile};
use forge_storage::{DataProvider, SettingsCatalog, TtsPipelineSettings};
use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use forge_transfer::{
    ActionDocument, BUNDLE_FORMAT_VERSION, BundleKind, ClosureRegistries, MANIFEST_ENTRY_NAME,
    OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION, OverlayDocument, PackDocuments, PackImportRequest,
    PackItemKey, PackItemKind, PackManifest, PackResolution, QueueDocument,
    SETUP_DOCUMENTS_VERSION, SetupDocuments, SetupImportRequest, SetupManifest, StepDocument,
    TtsDocument, VoicesDocument, apply_pack_import, apply_setup_import, backfill_overlay_content,
    delivered_content_keys, load_pack_inventory, overlay_content_fallbacks, plan_pack_import,
    stage_pack, stage_setup,
};
use forge_types::{
    ActionId, ArgStack, DEFAULT_QUEUE_ID, ExecutionMode, SubActionConfig, SubActionStep, Variant,
};
use time::OffsetDateTime;

const SCHEMA_BEFORE_BACKFILL: u32 = OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION - 1;
const SEND_KIND: &str = "overlay.send";
const TARGET_KEY: &str = "overlay_id";
const HEADLINE: &str = "headline";
const ALERT_KIND: &str = "overlay.alert";
const ACTION_ID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0A1";
const QUEUE_ID: &str = "00000000000000000000000000";
const ACTION_NAME: &str = "Send alert";
const PACK_DOCUMENTS_ENTRY: &str = "pack/documents.json";
const SETUP_DOCUMENTS_ENTRY: &str = "setup/documents.json";
const SHARED_OVERLAY: &str = "shared";
const SHARED_OVERLAY_NAME: &str = "Shared";
const LOCAL_HEADLINE: &str = "Local headline";
const BUNDLE_HEADLINE: &str = "Bundle headline";

type StoredOverlay = (String, String, OverlayConfig);

fn kinds() -> OverlayKindRegistry {
    let mut kinds = OverlayKindRegistry::new();
    register_builtin_kinds(&mut kinds).unwrap();
    kinds
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn texts<'k>(pairs: impl IntoIterator<Item = (&'k str, String)>) -> OverlayConfig {
    pairs
        .into_iter()
        .map(|(key, value)| (key.to_owned(), Variant::String(value)))
        .collect()
}

fn send_config(target: &str, content: OverlayConfig) -> SubActionConfig {
    let mut config = content;
    config.insert(TARGET_KEY.to_owned(), text(target));
    config
}

fn send_step(target: &str, content: OverlayConfig) -> SubActionStep {
    SubActionStep {
        kind_id: SEND_KIND.to_owned(),
        config: send_config(target, content),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn nested_send(target: &str, content: OverlayConfig) -> Variant {
    Variant::Object(BTreeMap::from([
        (STEP_KIND_KEY.to_owned(), text(SEND_KIND)),
        (
            STEP_CONFIG_KEY.to_owned(),
            Variant::Object(send_config(target, content)),
        ),
        ("enabled".to_owned(), Variant::Bool(false)),
    ]))
}

fn branch_holding(nested: Vec<Variant>) -> SubActionStep {
    SubActionStep {
        kind_id: "core.logic.if_then_else".to_owned(),
        config: BTreeMap::from([("then_chain".to_owned(), Variant::Array(nested))]),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn stored(id: &str, kind_id: &str, config: OverlayConfig) -> StoredOverlay {
    (id.to_owned(), kind_id.to_owned(), config)
}

fn marked_everywhere(descriptor: &dyn OverlayKindDescriptor) -> OverlayConfig {
    texts(
        descriptor
            .config_fields()
            .iter()
            .map(|sectioned| sectioned.field.key())
            .map(|key| (key, format!("marked {key}"))),
    )
}

async fn sql_backfilled(overlays: &[StoredOverlay], steps: &[SubActionStep]) -> Vec<SubActionStep> {
    let dir = tempfile::tempdir().unwrap();
    let pool = connect(&common::database_url(dir.path())).await.unwrap();
    MIGRATIONS
        .run_to(i64::from(SCHEMA_BEFORE_BACKFILL), &pool)
        .await
        .expect("the schema before the backfill");
    for (id, kind_id, config) in overlays {
        sqlx::query(
            "INSERT INTO overlays (id, display_name, kind_id, config, credential, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, 0, 0)",
        )
        .bind(id)
        .bind(id)
        .bind(kind_id)
        .bind(serde_json::to_string(config).unwrap())
        .bind(format!("credential-{id}"))
        .execute(&pool)
        .await
        .expect("a seeded overlay");
    }
    sqlx::query("INSERT INTO actions (id, sub_actions, name, queue_id) VALUES (?, ?, 'action', ?)")
        .bind(ACTION_ID)
        .bind(serde_json::to_string(steps).unwrap())
        .bind(QUEUE_ID)
        .execute(&pool)
        .await
        .expect("a seeded action");

    apply_migrations(&pool).await.expect("migrate");

    let migrated: String = sqlx::query_scalar("SELECT sub_actions FROM actions WHERE id = ?")
        .bind(ACTION_ID)
        .fetch_one(&pool)
        .await
        .unwrap();
    serde_json::from_str(&migrated).expect("the migrated steps decode")
}

fn rust_backfilled(overlays: &[StoredOverlay], steps: &[SubActionStep]) -> Vec<SubActionStep> {
    let fallbacks = overlay_content_fallbacks(
        &kinds(),
        overlays
            .iter()
            .map(|(id, kind_id, config)| (id.as_str(), kind_id.as_str(), config)),
    );
    let mut backfilled = steps.to_vec();
    backfill_overlay_content(&mut backfilled, &fallbacks);
    backfilled
}

fn delivered_defaults_as_migrated(kind_id: &str) -> BTreeMap<&'static str, &'static str> {
    let roster: &[(&str, &str)] = match kind_id {
        "overlay.alert" => &[
            ("headline", "Thanks for the sub!"),
            ("subline", "%sub_cumulative_months% months subscribed"),
            ("speech", ""),
        ],
        "overlay.blank" => &[("speech", "")],
        "overlay.card" => &[
            ("headline", "Welcome to the stream"),
            ("subline", "Say hi in chat"),
            ("speech", ""),
        ],
        "overlay.chat" => &[
            ("author", "%user_login%"),
            ("author_color", "#89dceb"),
            ("badges", ""),
            ("message", "%message_text%"),
            ("platform", ""),
            ("message_id", ""),
            ("user_id", ""),
            ("event", ""),
            ("avatar", ""),
            ("speech", ""),
        ],
        "overlay.frame" => &[("headline", ""), ("subline", "LIVE"), ("speech", "")],
        "overlay.goal" => &[
            ("label", "Sub goal"),
            ("value", "42"),
            ("target", "100"),
            ("speech", ""),
        ],
        "overlay.latest" => &[
            ("label", "Last donation"),
            ("headline", "%user_name%"),
            ("subline", "%amount_formatted%"),
            ("placeholder", "No donations yet"),
        ],
        "overlay.ticker" => &[
            ("headline", "Latest cheer: %bits_amount% bits"),
            ("subline", "\"%message_text%\""),
            ("speech", ""),
        ],
        _ => &[],
    };
    roster.iter().copied().collect()
}

fn mixed_step_tree(kinds: &OverlayKindRegistry) -> (Vec<StoredOverlay>, Vec<SubActionStep>) {
    let mut overlays = Vec::new();
    let mut steps = Vec::new();
    let mut nested = Vec::new();
    for descriptor in kinds.all() {
        let kind_id = descriptor.id();
        let delivered = delivered_content_keys(descriptor);
        let mut overlay = marked_everywhere(descriptor);
        if let Some(blank) = delivered.get(1) {
            overlay.insert(blank.clone(), text(""));
        }
        overlays.push(stored(kind_id, kind_id, overlay));
        let partial = texts(
            delivered
                .iter()
                .enumerate()
                .filter_map(|(index, key)| match index {
                    0 => None,
                    1 => Some((key.as_str(), String::new())),
                    2 => Some((key.as_str(), String::new())),
                    _ => Some((key.as_str(), format!("own {key}"))),
                }),
        );
        steps.push(send_step(kind_id, partial));
        nested.push(nested_send(kind_id, OverlayConfig::new()));
    }
    nested.push(nested_send("%overlay_target%", OverlayConfig::new()));
    nested.push(nested_send("deleted", OverlayConfig::new()));
    steps.push(branch_holding(nested));
    (overlays, steps)
}

fn delivered_with_stored_fallback(
    descriptor: &dyn OverlayKindDescriptor,
    stored: &OverlayConfig,
    supplied: &OverlayConfig,
    args: &ArgStack,
) -> OverlayConfig {
    let configured = effective_overlay_config(descriptor, stored);
    let implied = descriptor.implied_content(args);
    delivered_content_keys(descriptor)
        .into_iter()
        .filter_map(|key| {
            let value = supplied
                .get(&key)
                .filter(|value| **value != text(""))
                .or_else(|| configured.get(&key))?;
            let expanded = match value {
                Variant::String(template) => Variant::String(args.interpolate(template)),
                other => other.clone(),
            };
            let delivered = match implied.get(&key) {
                Some(implied) if expanded == text("") => implied.clone(),
                _ => expanded,
            };
            Some((key, delivered))
        })
        .collect()
}

fn alert_overlay_document(id: &str, headline: &str) -> OverlayDocument {
    let descriptor_schema = kinds().get(ALERT_KIND).unwrap().config_schema_version();
    OverlayDocument {
        id: id.to_owned(),
        display_name: SHARED_OVERLAY_NAME.to_owned(),
        kind_id: ALERT_KIND.to_owned(),
        enabled: true,
        position: 0,
        config: texts([(HEADLINE, headline.to_owned())]),
        config_schema_version: descriptor_schema,
        source_overrides: Vec::new(),
        files: Vec::new(),
    }
}

fn sending_action(id: ActionId, target: &str) -> ActionDocument {
    ActionDocument {
        id,
        name: ACTION_NAME.to_owned(),
        group: None,
        queue_id: DEFAULT_QUEUE_ID,
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::Sequential,
        description: None,
        steps: vec![StepDocument {
            kind_id: SEND_KIND.to_owned(),
            config: send_config(target, OverlayConfig::new()),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }],
        trigger_ids: Vec::new(),
    }
}

struct Store {
    dir: tempfile::TempDir,
    provider: Arc<dyn DataProvider>,
}

impl Store {
    async fn with_local_overlay(display_name: &str, headline: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let provider: Arc<dyn DataProvider> = Arc::new(common::open_backend(dir.path()).await);
        let repo = provider.overlay_repo();
        let schema = kinds().get(ALERT_KIND).unwrap().config_schema_version();
        let created = repo.create(display_name, ALERT_KIND, schema).await.unwrap();
        let mut definition = created;
        definition.config = texts([(HEADLINE, headline.to_owned())]);
        repo.save(&definition).await.unwrap();
        Self { dir, provider }
    }

    fn data_dir(&self) -> &Path {
        self.dir.path()
    }

    async fn sent_headline(&self) -> Option<Variant> {
        let actions = self.provider.action_repo().list().await.unwrap();
        let action = actions
            .iter()
            .find(|action| action.name == ACTION_NAME)
            .expect("the imported action");
        action.sub_actions[0].config.get(HEADLINE).cloned()
    }

    async fn import_pack(&self, bundle: PathBuf, replaced: Option<&str>) {
        let kinds = kinds();
        let sub_actions = SubActionRegistry::new();
        let triggers = TriggerRegistry::new();
        let registries = ClosureRegistries {
            sub_actions: &sub_actions,
            triggers: &triggers,
            overlays: &kinds,
        };
        let staged = stage_pack(bundle, self.data_dir().to_path_buf())
            .await
            .unwrap();
        let inventory = load_pack_inventory(self.provider.as_ref()).await.unwrap();
        let mut plan = plan_pack_import(&staged, &inventory, registries).unwrap();
        if let Some(id) = replaced {
            plan.set_resolution(
                &PackItemKey {
                    kind: PackItemKind::Overlay,
                    id: id.to_owned(),
                },
                PackResolution::Replace,
            )
            .unwrap();
        }
        apply_pack_import(PackImportRequest {
            provider: Arc::clone(&self.provider),
            registries,
            staged: &staged,
            plan,
            data_dir: self.data_dir().to_path_buf(),
            overlay_root: self.data_dir().join(OVERLAYS_DIR_NAME),
        })
        .await
        .unwrap();
    }

    async fn import_setup(&self, bundle: PathBuf) {
        let kinds = kinds();
        let sub_actions = SubActionRegistry::new();
        let triggers = TriggerRegistry::new();
        let settings_catalog = SettingsCatalog::core();
        let staged = stage_setup(bundle, self.data_dir().to_path_buf())
            .await
            .unwrap();
        apply_setup_import(SetupImportRequest {
            provider: Arc::clone(&self.provider),
            settings_catalog: &settings_catalog,
            hotkey_settings: &[],
            registries: ClosureRegistries {
                sub_actions: &sub_actions,
                triggers: &triggers,
                overlays: &kinds,
            },
            staged: &staged,
            data_dir: self.data_dir().to_path_buf(),
            overlay_root: self.data_dir().join(OVERLAYS_DIR_NAME),
        })
        .await
        .unwrap();
    }
}

fn bundle_file(dir: &Path, manifest: &[u8], documents_entry: &str, documents: &[u8]) -> PathBuf {
    common::write_bundle_file(
        dir,
        &[
            (MANIFEST_ENTRY_NAME, manifest),
            (documents_entry, documents),
        ],
    )
}

fn pack_bundle(dir: &Path, schema_version: u32, documents: &PackDocuments) -> PathBuf {
    let documents = serde_json::to_vec(documents).unwrap();
    let manifest = serde_json::to_vec(&PackManifest {
        format_version: BUNDLE_FORMAT_VERSION,
        kind: BundleKind::Pack,
        forge_version: "0.0.0".to_owned(),
        schema_version,
        created_at: OffsetDateTime::UNIX_EPOCH,
        name: "Alerts".to_owned(),
        author: String::new(),
        description: String::new(),
        required_integrations: Vec::new(),
        external_references: Vec::new(),
        unresolved_references: Vec::new(),
        unknown_kinds: Vec::new(),
        contents: vec![entry(PACK_DOCUMENTS_ENTRY, &documents)],
    })
    .unwrap();
    bundle_file(dir, &manifest, PACK_DOCUMENTS_ENTRY, &documents)
}

fn setup_bundle(dir: &Path, schema_version: u32, configuration: PackDocuments) -> PathBuf {
    let documents = serde_json::to_vec(&SetupDocuments {
        version: SETUP_DOCUMENTS_VERSION,
        configuration,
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
    })
    .unwrap();
    let manifest = serde_json::to_vec(&SetupManifest {
        format_version: BUNDLE_FORMAT_VERSION,
        kind: BundleKind::Setup,
        forge_version: "0.0.0".to_owned(),
        schema_version,
        created_at: OffsetDateTime::UNIX_EPOCH,
        contents: vec![entry(SETUP_DOCUMENTS_ENTRY, &documents)],
    })
    .unwrap();
    bundle_file(dir, &manifest, SETUP_DOCUMENTS_ENTRY, &documents)
}

mod migration {
    use super::*;

    #[tokio::test]
    async fn roster_covers_every_delivered_field_and_default() {
        let kinds = kinds();
        let mut drifted = Vec::new();
        for descriptor in kinds.all() {
            let kind_id = descriptor.id();
            let delivered = delivered_content_keys(descriptor);
            let defaults = delivered_defaults_as_migrated(kind_id);
            let overlays = [
                stored("defaults", kind_id, OverlayConfig::new()),
                stored("marked", kind_id, marked_everywhere(descriptor)),
            ];
            let steps = [
                send_step("defaults", OverlayConfig::new()),
                send_step("marked", OverlayConfig::new()),
            ];
            let expected = [
                send_config(
                    "defaults",
                    delivered
                        .iter()
                        .filter_map(|key| Some((key.clone(), text(defaults.get(key.as_str())?))))
                        .filter(|(_, value)| *value != text(""))
                        .collect(),
                ),
                send_config(
                    "marked",
                    texts(
                        delivered
                            .iter()
                            .map(|key| (key.as_str(), format!("marked {key}"))),
                    ),
                ),
            ];

            let migrated = sql_backfilled(&overlays, &steps).await;

            let filled: Vec<_> = migrated.into_iter().map(|step| step.config).collect();
            if filled != expected {
                drifted.push(format!(
                    "{kind_id}:\n  roster:   {filled:?}\n  expected: {expected:?}"
                ));
            }
        }
        assert!(
            drifted.is_empty(),
            "the migration roster drifted from the kinds' delivered fields:\n{}",
            drifted.join("\n")
        );
    }

    #[tokio::test]
    async fn fills_mixed_step_tree_like_import_backfill() {
        let (overlays, steps) = mixed_step_tree(&kinds());

        let by_rule = rust_backfilled(&overlays, &steps);
        let by_migration = sql_backfilled(&overlays, &steps).await;

        assert_ne!(by_rule, steps, "the fixture must exercise a fill");
        assert_eq!(by_migration, by_rule);
    }
}

mod backfill {
    use super::*;

    #[test]
    fn preserves_delivery_for_every_kind() {
        let kinds = kinds();
        let args = ArgStack::new()
            .set("user".to_owned(), text("Nova"))
            .set("message_text".to_owned(), text("hello"));
        let mut diverged = Vec::new();
        for descriptor in kinds.all() {
            let delivered = delivered_content_keys(descriptor);
            let every = |value: &dyn Fn(&str) -> String| {
                texts(delivered.iter().map(|key| (key.as_str(), value(key))))
            };
            let stored_configs = [
                ("nothing stored", OverlayConfig::new()),
                (
                    "every key stored",
                    every(&|key| format!("stored {key} %user%")),
                ),
                ("every key stored blank", every(&|_| String::new())),
            ];
            let step_configs = [
                ("bare step", OverlayConfig::new()),
                ("blank step", every(&|_| String::new())),
                (
                    "filled step",
                    every(&|key| format!("step {key} %message_text%")),
                ),
            ];
            for (stored_label, stored) in &stored_configs {
                for (step_label, step) in &step_configs {
                    let before = delivered_with_stored_fallback(descriptor, stored, step, &args);
                    let backfilled = rust_backfilled(
                        &[(
                            SHARED_OVERLAY.to_owned(),
                            descriptor.id().to_owned(),
                            stored.clone(),
                        )],
                        &[send_step(SHARED_OVERLAY, step.clone())],
                    );
                    let after = delivered_content(descriptor, &backfilled[0].config, &args);
                    if before != after {
                        diverged.push(format!(
                            "{} / {stored_label} / {step_label}:\n  before: {before:?}\n  after:  {after:?}",
                            descriptor.id()
                        ));
                    }
                }
            }
        }
        assert!(
            diverged.is_empty(),
            "delivery changed for existing steps:\n{}",
            diverged.join("\n")
        );
    }
}

async fn pack_sent_headline(schema_version: u32) -> Option<Variant> {
    let store = Store::with_local_overlay(SHARED_OVERLAY_NAME, LOCAL_HEADLINE).await;
    let documents = PackDocuments {
        overlays: vec![alert_overlay_document(SHARED_OVERLAY, BUNDLE_HEADLINE)],
        actions: vec![sending_action(ActionId::new(), SHARED_OVERLAY)],
        ..empty_documents()
    };
    let bundle = pack_bundle(store.data_dir(), schema_version, &documents);

    store.import_pack(bundle, Some(SHARED_OVERLAY)).await;

    store.sent_headline().await
}

async fn setup_sent_headline(schema_version: u32) -> Option<Variant> {
    let store = Store::with_local_overlay(SHARED_OVERLAY_NAME, LOCAL_HEADLINE).await;
    let configuration = PackDocuments {
        queues: vec![QueueDocument {
            id: DEFAULT_QUEUE_ID,
            name: "Default".to_owned(),
            description: String::new(),
            concurrency: 1,
        }],
        overlays: vec![alert_overlay_document(SHARED_OVERLAY, BUNDLE_HEADLINE)],
        actions: vec![sending_action(ActionId::new(), SHARED_OVERLAY)],
        ..empty_documents()
    };
    let bundle = setup_bundle(store.data_dir(), schema_version, configuration);

    store.import_setup(bundle).await;

    store.sent_headline().await
}

mod pack_import {
    use super::*;

    #[tokio::test]
    async fn fills_send_step_from_bundled_overlay_when_written_before_content_move() {
        assert_eq!(
            pack_sent_headline(SCHEMA_BEFORE_BACKFILL).await,
            Some(text(BUNDLE_HEADLINE))
        );
    }

    #[tokio::test]
    async fn leaves_send_step_unfilled_when_written_after_content_move() {
        assert_eq!(
            pack_sent_headline(OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION).await,
            None
        );
    }

    #[tokio::test]
    async fn fills_send_step_from_local_overlay_when_pack_lacks_it() {
        let store = Store::with_local_overlay(SHARED_OVERLAY_NAME, LOCAL_HEADLINE).await;
        let documents = PackDocuments {
            actions: vec![sending_action(ActionId::new(), SHARED_OVERLAY)],
            ..empty_documents()
        };
        let bundle = pack_bundle(store.data_dir(), SCHEMA_BEFORE_BACKFILL, &documents);

        store.import_pack(bundle, None).await;

        assert_eq!(store.sent_headline().await, Some(text(LOCAL_HEADLINE)));
    }
}

mod setup_import {
    use super::*;

    #[tokio::test]
    async fn fills_send_step_from_bundled_overlay_when_written_before_content_move() {
        assert_eq!(
            setup_sent_headline(SCHEMA_BEFORE_BACKFILL).await,
            Some(text(BUNDLE_HEADLINE))
        );
    }

    #[tokio::test]
    async fn leaves_send_step_unfilled_when_written_after_content_move() {
        assert_eq!(
            setup_sent_headline(OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION).await,
            None
        );
    }
}
