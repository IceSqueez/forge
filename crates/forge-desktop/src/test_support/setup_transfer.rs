use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_events::{Event, EventSource};
use forge_speech_types::{AliasId, AssignmentStrategy, IgnoreProfile, VoiceAlias};
use forge_speech_types::{AliasState, EngineId, VoiceId};
use forge_storage::settings::core_settings;
use forge_storage::{
    BanLedgerEntry, BanLedgerKey, BanOrigin, CredentialId, FilterRule, FilterRuleKind,
    LatestRecord, MediaBlobId, StoreChange, StoredClip, TtsPipelineSettings, clip_source_referrer,
    load_setting_rows,
};
use forge_storage::{RowClasses, SettingDisclosure, SettingPortability, SettingSkip};
use forge_transfer::{
    SetupExportRequest, SetupImportOutcome, SetupImportRequest, StagedSetup, TransferError,
    apply_setup_import, stage_setup, write_setup,
};
use forge_types::{
    Action, ActionId, CurrencyCode, Donation, DonationOrigin, Donor, EventId, ExecutionMode,
    IntegrationId, ModerationMarks, MoneyAmount, PlatformId, Queue, TriggerInstance,
    UnifiedChatRow, Variant,
};
use time::OffsetDateTime;
use ulid::Ulid;

use crate::app::settings_catalog::registered_settings_catalog;

use forge_host::test_support::pack_fixture::{
    Fixture, Registries, SECRET_TOKEN, Store, files_under, seed,
};

const COUNTER: &str = "counter";
const SCRATCH: &str = "scratch";
const CLIP_HOTKEY: &str = "Ctrl+F1";
const SOURCE_THEME: &str = "source-theme";
const TARGET_THEME: &str = "target-theme";
const ENGINE_PARAMS_KEY: &str = "tts.engine_params.piper";
const UNCLASSIFIED_KEY: &str = "ui.last_note";
const BAN_CHANNEL: &str = "channel";
const LATEST_SLOT: &str = "latest_donation";
const ALIASED_VIEWER: &str = "aliased-viewer";
const ALIASED_VIEWER_KEY: &str = "twitch:aliased-viewer";
const SOURCE_PROVISIONAL_ALIAS: &str = "viewer-a";
const TARGET_PROVISIONAL_ALIAS: &str = "viewer-b";

type Settings = BTreeMap<String, String>;

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_790_000_000 + seconds).unwrap()
}

async fn set_settings(store: &Store, pairs: &[(&str, &str)]) {
    let catalog = registered_settings_catalog();
    for (k, v) in pairs {
        match catalog.admit(k, v) {
            Ok(row) => store
                .sqlite
                .seed_foreign_setting(k, v, Some(row.classes()))
                .await
                .unwrap(),
            Err(_) => store.sqlite.seed_foreign_setting(k, v, None).await.unwrap(),
        }
    }
}

async fn set_settings_stored_portable(store: &Store, pairs: &[(&str, &str)]) {
    let classes = RowClasses {
        portability: SettingPortability::Portable,
        disclosure: SettingDisclosure::Withheld,
    };
    for (k, v) in pairs {
        store
            .sqlite
            .seed_foreign_setting(k, v, Some(classes))
            .await
            .unwrap();
    }
}

async fn settings_of(store: &Store) -> Settings {
    load_setting_rows(store.provider.settings_repo().as_ref())
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.key().to_owned(), row.value().to_owned()))
        .collect()
}

async fn stored_portable_settings_of(store: &Store) -> Settings {
    load_setting_rows(store.provider.settings_repo().as_ref())
        .await
        .unwrap()
        .into_iter()
        .filter(|row| row.classes().portability == SettingPortability::Portable)
        .map(|row| (row.key().to_owned(), row.value().to_owned()))
        .collect()
}

fn alias(viewer: &str, voice: &str) -> VoiceAlias {
    VoiceAlias {
        id: AliasId::generate(),
        alias_key: viewer.to_owned(),
        viewer_name: format!("{viewer} name"),
        engine_id: EngineId("piper".to_owned()),
        voice_id: VoiceId(voice.to_owned()),
        pitch_semitones: Some(1.5),
        rate_multiplier: None,
        state: AliasState::Active,
    }
}

fn filter_rule(id: &str, pattern: &str) -> FilterRule {
    FilterRule {
        id: id.to_owned(),
        name: format!("{id} rule"),
        enabled: true,
        position: 0,
        kind: FilterRuleKind::Literal {
            pattern: pattern.to_owned(),
            replacement: "*".to_owned(),
            match_inside_words: false,
        },
    }
}

async fn sight_aliased_viewer(store: &Store) {
    store
        .provider
        .viewer_repo()
        .record_messages(&[forge_storage::ViewerMessage {
            platform: PlatformId::Twitch,
            viewer_id: ALIASED_VIEWER.to_owned(),
            username: ALIASED_VIEWER.to_owned(),
        }])
        .await
        .unwrap();
}

async fn seed_source_extras(store: &Store, f: &Fixture) {
    let p = store.provider.as_ref();
    p.globals_repo()
        .set(COUNTER, Variant::Int(42), true)
        .await
        .unwrap();
    p.globals_repo()
        .set(SCRATCH, Variant::String("tmp".to_owned()), false)
        .await
        .unwrap();
    let clips = p.soundboard_clips_repo();
    let clip = clips.get(f.clip).await.unwrap().unwrap();
    clips
        .save(&StoredClip {
            hotkey: Some(CLIP_HOTKEY.to_owned()),
            ..clip
        })
        .await
        .unwrap();
    let tts = p.tts_filters_repo();
    tts.set_pipeline_settings(&TtsPipelineSettings {
        skip_longer_than: true,
        longer_than_max_chars: 120,
        skip_starts_with_bang: true,
        ..TtsPipelineSettings::default()
    })
    .await
    .unwrap();
    tts.replace_rules(&[filter_rule("source", "darn")])
        .await
        .unwrap();
    let voices = p.voice_alias_repo();
    voices
        .upsert(&alias(ALIASED_VIEWER_KEY, "en_US-amy"))
        .await
        .unwrap();
    voices
        .upsert(&alias(SOURCE_PROVISIONAL_ALIAS, "en_US-joe"))
        .await
        .unwrap();
    voices
        .set_strategy(&AssignmentStrategy::Random)
        .await
        .unwrap();
    p.commit_changes(&[StoreChange::SetIgnoreProfile(Box::new(IgnoreProfile {
        excluded_voice_ids: Vec::new(),
        excluded_locales: vec!["de-DE".to_owned()],
    }))])
    .await
    .unwrap();
    set_settings(
        store,
        &[
            (core_settings::THEME.name(), SOURCE_THEME),
            (ENGINE_PARAMS_KEY, "{\"speed\":1.2}"),
            (forge_hotkey::HOLD_CEILING.name(), "9"),
            (
                crate::app::window_placement::WINDOW_PLACEMENT.name(),
                "source-window",
            ),
            (
                core_settings::AUDIO_OUTPUT_DEVICE_ID.name(),
                "source-speakers",
            ),
        ],
    )
    .await;
}

async fn seed_target_extras(store: &Store, f: &Fixture) {
    let p = store.provider.as_ref();
    let archived = Action {
        id: ActionId::new(),
        name: "Target archived".to_owned(),
        group: None,
        queue_id: f.queue,
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::default(),
        description: None,
        sub_actions: Vec::new(),
    };
    let actions = p.action_repo();
    actions.save(&archived).await.unwrap();
    assert!(actions.archive(archived.id).await.unwrap());
    p.tts_filters_repo()
        .replace_rules(&[filter_rule("target", "heck")])
        .await
        .unwrap();
    p.voice_alias_repo()
        .upsert(&alias(TARGET_PROVISIONAL_ALIAS, "en_GB-alan"))
        .await
        .unwrap();
    set_settings(
        store,
        &[
            (core_settings::THEME.name(), TARGET_THEME),
            (forge_settings::DENSITY.name(), "compact"),
            (
                crate::app::window_placement::WINDOW_PLACEMENT.name(),
                "target-window",
            ),
            (
                core_settings::AUDIO_OUTPUT_DEVICE_ID.name(),
                "target-speakers",
            ),
            (forge_ui_base::STAY_AWAKE.name(), "true"),
            (UNCLASSIFIED_KEY, "target-note"),
        ],
    )
    .await;
    let overlay = p
        .overlay_repo()
        .create("Target only", "overlay.alert", 1)
        .await
        .unwrap();
    let overlay_dir = store.overlay_root().join(overlay.id.as_str());
    std::fs::create_dir_all(&overlay_dir).unwrap();
    std::fs::write(overlay_dir.join("target.css"), b"body {}").unwrap();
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
        .insert_batch(&[std::sync::Arc::new(
            (Event {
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
            })
            .clone(),
        )])
        .await
        .unwrap();
    p.chat_history_repo()
        .append_batch(std::slice::from_ref(&chat_row(marker)))
        .await
        .unwrap();
    p.viewer_repo()
        .record_messages(&[forge_storage::ViewerMessage {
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

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ScriptView {
    id: String,
    name: String,
    body: String,
    enabled: bool,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ClipView {
    id: String,
    name: String,
    volume_bits: u32,
    hotkey: Option<String>,
    category: String,
    loop_playback: bool,
    source_blob: Option<MediaBlobId>,
}

#[derive(Debug, PartialEq)]
struct OverlayView {
    name: String,
    kind_id: String,
    enabled: bool,
    config: serde_json::Value,
    source_overrides: Vec<String>,
}

#[derive(Debug, PartialEq)]
struct ConfigView {
    actions: Vec<Action>,
    links: Vec<(ActionId, Vec<forge_types::TriggerInstanceId>)>,
    triggers: Vec<TriggerInstance>,
    queues: Vec<Queue>,
    scripts: Vec<ScriptView>,
    persisted_globals: Vec<(String, Variant)>,
    clips: Vec<ClipView>,
    overlays: Vec<OverlayView>,
    overlay_files: Vec<(String, PathBuf, Vec<u8>)>,
    media: Vec<String>,
    tts_pipeline: TtsPipelineSettings,
    filter_rules: Vec<FilterRule>,
    voice_aliases: serde_json::Value,
    voice_strategy: AssignmentStrategy,
    ignore_profile: serde_json::Value,
    portable_settings: Settings,
}

async fn config_of(store: &Store) -> ConfigView {
    let p = store.provider.as_ref();
    let overlay_rows = p.overlay_repo().list().await.unwrap();
    let overlay_name: BTreeMap<String, String> = overlay_rows
        .iter()
        .map(|o| (o.id.as_str().to_owned(), o.display_name.clone()))
        .collect();
    let mut actions = p.action_repo().list().await.unwrap();
    actions.sort_by_key(|a| a.id);
    for action in &mut actions {
        for step in &mut action.sub_actions {
            if step.kind_id == forge_overlay::OVERLAY_SEND_KIND_ID
                && let Some(Variant::String(target)) =
                    step.config.get_mut(forge_overlay::OVERLAY_TARGET_KEY)
                && let Some(name) = overlay_name.get(target.as_str())
            {
                *target = name.clone();
            }
        }
    }
    let mut links = Vec::new();
    for action in &actions {
        links.push((action.id, store.linked(action.id).await));
    }
    let mut triggers = p.trigger_instance_repo().list_all().await.unwrap();
    triggers.sort_by_key(|t| t.id);
    let mut queues = p.queue_repo().list().await.unwrap();
    queues.sort_by_key(|q| q.id);
    let mut scripts: Vec<_> = p
        .script_repo()
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|s| ScriptView {
            id: s.id.to_string(),
            name: s.name,
            body: s.body,
            enabled: s.enabled,
        })
        .collect();
    scripts.sort();
    let mut persisted_globals: Vec<_> = p
        .globals_repo()
        .list()
        .await
        .unwrap()
        .into_iter()
        .filter(|g| g.persisted)
        .map(|g| (g.name, g.value))
        .collect();
    persisted_globals.sort_by(|a, b| a.0.cmp(&b.0));
    let media_repo = p.media_repo();
    let mut clips = Vec::new();
    for clip in p.soundboard_clips_repo().list().await.unwrap() {
        clips.push(ClipView {
            id: clip.id.to_string(),
            name: clip.name,
            volume_bits: clip.volume.to_bits(),
            hotkey: clip.hotkey,
            category: clip.category,
            loop_playback: clip.loop_playback,
            source_blob: media_repo
                .blob_of(&clip_source_referrer(clip.id))
                .await
                .unwrap(),
        });
    }
    clips.sort();
    let mut overlays: Vec<_> = overlay_rows
        .into_iter()
        .map(|o| OverlayView {
            name: o.display_name,
            kind_id: o.kind_id,
            enabled: o.enabled,
            config: serde_json::to_value(o.config).unwrap(),
            source_overrides: o.source_overrides,
        })
        .collect();
    overlays.sort_by(|a, b| a.name.cmp(&b.name));
    let mut overlay_files: Vec<_> = files_under(&store.overlay_root())
        .into_iter()
        .map(|(path, bytes)| {
            let mut parts = path.components();
            let id = parts
                .next()
                .unwrap()
                .as_os_str()
                .to_string_lossy()
                .into_owned();
            let name = overlay_name.get(&id).cloned().unwrap_or(id);
            (name, parts.as_path().to_path_buf(), bytes)
        })
        .collect();
    overlay_files.sort();
    let mut media: Vec<_> = media_repo
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|blob| blob.id.as_str().to_owned())
        .collect();
    media.sort();
    let tts = p.tts_filters_repo();
    let voices = p.voice_alias_repo();
    let aliases = voices.list_portable().await.unwrap();
    ConfigView {
        actions,
        links,
        triggers,
        queues,
        scripts,
        persisted_globals,
        clips,
        overlays,
        overlay_files,
        media,
        tts_pipeline: tts.get_pipeline_settings().await.unwrap(),
        filter_rules: tts.list_rules().await.unwrap(),
        voice_aliases: serde_json::to_value(aliases).unwrap(),
        voice_strategy: voices.get_strategy().await.unwrap(),
        ignore_profile: serde_json::to_value(voices.get_ignore_profile().await.unwrap()).unwrap(),
        portable_settings: stored_portable_settings_of(store).await,
    }
}

async fn export_setup(store: &Store) -> PathBuf {
    write_setup(SetupExportRequest {
        provider: Arc::clone(&store.provider),
        overlay_root: store.overlay_root(),
        destination: store
            .data_dir()
            .join(format!("{}.forgebundle", Ulid::generate())),
    })
    .await
    .unwrap()
}

async fn stage(store: &Store, bundle: &Path) -> StagedSetup {
    stage_setup(bundle.to_path_buf(), store.data_dir().to_path_buf())
        .await
        .unwrap()
}

async fn import(
    store: &Store,
    registries: &Registries,
    bundle: &Path,
) -> Result<SetupImportOutcome, TransferError> {
    let staged = stage(store, bundle).await;
    apply_setup_import(SetupImportRequest {
        provider: Arc::clone(&store.provider),
        settings_catalog: &registered_settings_catalog(),
        hotkey_settings: &[],
        registries: registries.closure(),
        staged: &staged,
        data_dir: store.data_dir().to_path_buf(),
        overlay_root: store.overlay_root(),
    })
    .await
}

struct Migration {
    registries: Registries,
    source: Store,
    target: Store,
    bundle: PathBuf,
}

async fn source_and_target() -> Migration {
    let registries = Registries::real().await;
    let source = Store::open().await;
    let source_fixture = seed(&source).await;
    sight_aliased_viewer(&source).await;
    seed_source_extras(&source, &source_fixture).await;
    seed_history(&source, "source").await;
    let bundle = export_setup(&source).await;
    let target = Store::open().await;
    let target_fixture = seed(&target).await;
    sight_aliased_viewer(&target).await;
    seed_target_extras(&target, &target_fixture).await;
    seed_history(&target, "target").await;
    Migration {
        registries,
        source,
        target,
        bundle,
    }
}

impl Migration {
    async fn import(&self) -> Result<SetupImportOutcome, TransferError> {
        import(&self.target, &self.registries, &self.bundle).await
    }
}

mod import {
    use super::*;

    #[tokio::test]
    async fn makes_target_configuration_equal_source() {
        let m = source_and_target().await;

        m.import().await.unwrap();

        assert_eq!(config_of(&m.target).await, config_of(&m.source).await);
    }

    #[tokio::test]
    async fn keeps_target_machine_local_settings() {
        let m = source_and_target().await;
        let machine_local = |settings: Settings, portable: &Settings| -> Settings {
            settings
                .into_iter()
                .filter(|(k, _)| {
                    !portable.contains_key(k)
                        && k != core_settings::VOICE_ASSIGNMENT_STRATEGY.name()
                })
                .collect()
        };
        let before = machine_local(
            settings_of(&m.target).await,
            &stored_portable_settings_of(&m.target).await,
        );

        m.import().await.unwrap();

        assert_eq!(
            machine_local(
                settings_of(&m.target).await,
                &stored_portable_settings_of(&m.target).await
            ),
            before
        );
    }

    struct GuardedImport {
        guarded: Vec<(&'static str, &'static str)>,
        settings: Settings,
        refused_as_not_portable: BTreeSet<String>,
    }

    async fn import_loosened_network_exposure() -> GuardedImport {
        let (registries, store, _f) = source_only().await;
        let guarded = [
            (
                forge_server::settings::BIND_ADDRESS.name(),
                "127.0.0.1",
                "0.0.0.0",
            ),
            (
                forge_server::settings::LAN_BIND_ENABLED.name(),
                "false",
                "true",
            ),
            (
                forge_server::settings::AUTH_REQUIRED_FOR_READS.name(),
                "true",
                "false",
            ),
            (
                forge_server::settings::HTTP_OVERLAY_REQUIRE_TOKEN.name(),
                "true",
                "false",
            ),
            (
                forge_server::settings::OVERLAY_CORS_ANY_ORIGIN.name(),
                "false",
                "true",
            ),
            (
                forge_server::settings::ADDITIONAL_ORIGINS.name(),
                "[]",
                "[\"https://attacker.example\"]",
            ),
            (
                core_settings::SERVER_OVERLAY_ROOT.name(),
                "/home/local/overlays",
                "/etc",
            ),
            (
                forge_script::settings::HTTP_ALLOWED_DOMAINS.name(),
                "[\"api.example.com\"]",
                "[\"*\"]",
            ),
            (
                forge_script::settings::HTTP_ALLOW_LOCAL.name(),
                "false",
                "true",
            ),
            (forge_engine::CORE_HTTP_ALLOW_LOCAL.name(), "false", "true"),
        ];
        let loosened: Vec<(&str, &str)> =
            guarded.iter().map(|(k, _, loose)| (*k, *loose)).collect();
        let local: Vec<(&'static str, &'static str)> =
            guarded.iter().map(|(k, safe, _)| (*k, *safe)).collect();
        set_settings_stored_portable(&store, &loosened).await;
        let bundle = export_setup(&store).await;
        set_settings_stored_portable(&store, &local).await;
        let staged = stage(&store, &bundle).await;
        assert!(
            local
                .iter()
                .all(|(k, _)| staged.documents().settings.contains_key(*k)),
            "the setup does not carry every guarded key, so the import proves nothing"
        );

        let outcome = import(&store, &registries, &bundle).await.unwrap();

        GuardedImport {
            settings: settings_of(&store).await,
            refused_as_not_portable: outcome
                .skipped_settings
                .iter()
                .filter(|skipped| skipped.reason == SettingSkip::NotPortable)
                .map(|skipped| skipped.key.clone())
                .collect(),
            guarded: local,
        }
    }

    #[tokio::test]
    async fn keeps_local_network_exposure_http_trust_values() {
        let imported = import_loosened_network_exposure().await;

        let changed: Vec<&str> = imported
            .guarded
            .iter()
            .filter(|(k, safe)| imported.settings.get(*k).map(String::as_str) != Some(*safe))
            .map(|(k, _)| *k)
            .collect();
        assert_eq!(changed, Vec::<&str>::new());
    }

    #[tokio::test]
    async fn refuses_network_exposure_http_trust_keys_as_not_portable() {
        let imported = import_loosened_network_exposure().await;

        let guarded: BTreeSet<String> = imported
            .guarded
            .iter()
            .map(|(k, _)| (*k).to_owned())
            .collect();
        assert_eq!(imported.refused_as_not_portable, guarded);
    }
}

mod export {
    use super::*;

    #[tokio::test]
    async fn carries_no_credentials_history_or_machine_local_settings() {
        let m = source_and_target().await;
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(std::fs::File::open(&m.bundle).unwrap())
            .read_to_end(&mut raw)
            .unwrap();
        let raw = String::from_utf8_lossy(&raw);

        for leaked in [
            SECRET_TOKEN,
            "source-kick-token",
            "kick:broadcaster",
            "source-event",
            "source-author",
            "source-viewer",
            "source-donor",
            "source-banned",
            "source-latest",
            "source-window",
            "source-speakers",
            forge_host::test_support::pack_fixture::SECRET_SETTING,
        ] {
            assert!(!raw.contains(leaked), "setup bytes carry {leaked:?}");
        }
    }

    async fn carried_settings() -> Settings {
        let (_registries, store, _f) = source_only().await;
        let bundle = export_setup(&store).await;
        stage(&store, &bundle).await.documents().settings.clone()
    }

    #[tokio::test]
    async fn carries_owner_declared_portable_setting() {
        let carried = carried_settings().await;

        assert_eq!(
            carried.get(forge_hotkey::HOLD_CEILING.name()).cloned(),
            Some("9".to_owned())
        );
    }

    #[tokio::test]
    async fn withholds_owner_declared_machine_local_setting() {
        let carried = carried_settings().await;

        assert!(!carried.contains_key(crate::app::window_placement::WINDOW_PLACEMENT.name()));
    }
}

async fn source_only() -> (Registries, Store, Fixture) {
    let registries = Registries::real().await;
    let store = Store::open().await;
    let f = seed(&store).await;
    seed_source_extras(&store, &f).await;
    (registries, store, f)
}
