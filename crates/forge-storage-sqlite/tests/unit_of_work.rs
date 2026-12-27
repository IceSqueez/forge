#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use std::path::PathBuf;

use forge_storage::settings::core_settings;
use forge_storage::{
    DataProvider, MediaBlobId, NewOverlay, OverlayConfig, OverlayDefinition, OverlayId,
    ScriptRecord, StorageError, StoreChange, StoredClip, TriggerWiring, clip_source_referrer,
    setting_row,
};
use forge_storage_sqlite::{OpenConfig, SqliteBackend};
use forge_types::{
    Action, ClipId, DEFAULT_QUEUE_ID, OutputDevice, OverlayCredential, PermissionRung, Queue,
    QueueId, ScriptContract, ScriptId, TriggerConfig, TriggerInstance, TriggerInstanceId, Variant,
};
use rstest::rstest;
use sqlx::SqlitePool;
use sqlx::sqlite::SqlitePoolOptions;
use tempfile::TempDir;
use time::OffsetDateTime;

const OGG: &[u8] = b"OggS\x00\x02\x00\x00unit of work";
const TRACKED_TABLES: [&str; 8] = [
    "queues",
    "scripts",
    "globals",
    "actions",
    "trigger_instances",
    "action_trigger_instances",
    "settings",
    "overlays",
];

struct Store {
    backend: SqliteBackend,
    side: SqlitePool,
    _dir: TempDir,
}

async fn open() -> Store {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite:{}", dir.path().join("test.db").display());
    let backend = SqliteBackend::open(OpenConfig::fixed_key(
        &url,
        [0xab; 32],
        dir.path().join("media"),
    ))
    .await
    .unwrap();
    let side = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .unwrap();
    Store {
        backend,
        side,
        _dir: dir,
    }
}

impl Store {
    async fn row_counts(&self) -> Vec<(&'static str, i64)> {
        let mut counts = Vec::new();
        for table in TRACKED_TABLES {
            let count: i64 =
                sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                    .fetch_one(&self.side)
                    .await
                    .unwrap();
            counts.push((table, count));
        }
        counts
    }

    async fn refuse(&self, statement: &str, table: &str) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE TRIGGER refuse_{table} BEFORE {statement} ON {table}
             BEGIN SELECT RAISE(ABORT, 'refused'); END"
        )))
        .execute(&self.side)
        .await
        .unwrap();
    }

    async fn seed_action(&self) -> Action {
        let action = action(DEFAULT_QUEUE_ID);
        self.backend.action_repo().save(&action).await.unwrap();
        action
    }

    async fn commit_overlay_wiring(&self, wiring: &TriggerWiring) -> Result<(), StorageError> {
        self.backend
            .trigger_instance_repo()
            .commit_overlay_wiring(wiring)
            .await
    }

    async fn stored_blob(&self) -> MediaBlobId {
        self.backend
            .media_repo()
            .store("ding.ogg", OGG.to_vec())
            .await
            .unwrap()
            .id
    }
}

fn queue() -> Queue {
    Queue {
        id: QueueId::new(),
        name: "alerts".to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::MIN,
    }
}

fn action(queue_id: QueueId) -> Action {
    common::action_named("alert", queue_id)
}

fn instance() -> TriggerInstance {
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

fn script() -> ScriptRecord {
    let now = OffsetDateTime::now_utc();
    ScriptRecord {
        id: ScriptId::new(),
        name: "greet".to_owned(),
        body: "let x = 1;".to_owned(),
        contract: ScriptContract::default(),
        enabled: true,
        created_at: now,
        last_modified: now,
    }
}

fn clip() -> StoredClip {
    StoredClip {
        id: ClipId::new(),
        name: "airhorn".to_owned(),
        file_path: PathBuf::from("/clips/airhorn.ogg"),
        volume: 1.0,
        output_device: OutputDevice::Default,
        hotkey: None,
        created_at: OffsetDateTime::UNIX_EPOCH,
        category: String::new(),
        loop_playback: false,
        duration_secs: None,
        builtin_id: None,
    }
}

fn missing_overlay() -> OverlayDefinition {
    OverlayDefinition {
        id: OverlayId::new("nowhere"),
        display_name: "Nowhere".to_owned(),
        kind_id: "overlay.alert".to_owned(),
        enabled: true,
        position: 0,
        config: OverlayConfig::new(),
        config_schema_version: 1,
        generator_version: 0,
        source_overrides: Vec::new(),
        credential: OverlayCredential::new("2f8b1d0c9a7e6f5b4c3d2e1f0a9b8c7d"),
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
    }
}

fn new_overlay(id: &str) -> NewOverlay {
    NewOverlay {
        id: OverlayId::new(id),
        display_name: id.to_owned(),
        kind_id: "overlay.alert".to_owned(),
        enabled: true,
        position: None,
        config: OverlayConfig::new(),
        config_schema_version: 1,
        source_overrides: Vec::new(),
    }
}

fn wiring() -> TriggerWiring {
    TriggerWiring {
        action: action(DEFAULT_QUEUE_ID),
        instance: Some(instance()),
    }
}

async fn commit_deleting_action_with_default_queue(
    store: &Store,
    action: &Action,
) -> Result<(), StorageError> {
    store
        .backend
        .commit_changes(&[
            StoreChange::DeleteAction(action.id),
            StoreChange::DeleteQueue(DEFAULT_QUEUE_ID),
        ])
        .await
}

mod batch {
    use super::*;

    #[tokio::test]
    async fn failure_leaves_every_change_unwritten() {
        let store = open().await;
        let before = store.row_counts().await;
        let queue = queue();
        let action = action(queue.id);
        let trigger = instance();

        let failed = store
            .backend
            .commit_changes(&[
                StoreChange::SaveQueue(queue),
                StoreChange::SaveScript(Box::new(script())),
                StoreChange::SetGlobal {
                    name: "score".to_owned(),
                    value: Variant::Int(1),
                    persisted: true,
                },
                StoreChange::SaveAction(Box::new(action.clone())),
                StoreChange::SaveTrigger(Box::new(trigger.clone())),
                StoreChange::LinkTrigger {
                    action: action.id,
                    trigger: trigger.id,
                },
                StoreChange::PutSetting(
                    setting_row(&core_settings::EVENT_LOG_RETENTION_DAYS, &3).unwrap(),
                ),
                StoreChange::CreateOverlay(Box::new(new_overlay("first"))),
                StoreChange::SaveOverlay(Box::new(missing_overlay())),
                StoreChange::CreateOverlay(Box::new(new_overlay("after-the-failure"))),
            ])
            .await;

        assert!(
            matches!(failed, Err(StorageError::NotFound { .. })),
            "{failed:?}"
        );
        assert_eq!(store.row_counts().await, before);
    }

    #[tokio::test]
    async fn failure_restores_preceding_delete() {
        let store = open().await;
        let seeded = store.seed_action().await;

        let failed = commit_deleting_action_with_default_queue(&store, &seeded).await;

        assert!(
            matches!(failed, Err(StorageError::DefaultQueueUndeletable)),
            "{failed:?}"
        );
        assert!(
            store
                .backend
                .action_repo()
                .get(seeded.id)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn advances_catalog_revision_once_for_many_changes() {
        let store = open().await;
        let queue = queue();
        let action = action(queue.id);
        let revision = store.backend.catalog_revision();
        let before = revision.current();

        store
            .backend
            .commit_changes(&[
                StoreChange::SaveQueue(queue),
                StoreChange::SaveAction(Box::new(action)),
                StoreChange::SaveTrigger(Box::new(instance())),
                StoreChange::SaveScript(Box::new(script())),
            ])
            .await
            .unwrap();

        assert_eq!(revision.current(), before + 1);
    }

    #[tokio::test]
    async fn keeps_catalog_revision_when_outside_catalog() {
        let store = open().await;
        let revision = store.backend.catalog_revision();
        let before = revision.current();

        store
            .backend
            .commit_changes(&[StoreChange::SetGlobal {
                name: "score".to_owned(),
                value: Variant::Int(1),
                persisted: true,
            }])
            .await
            .unwrap();

        assert_eq!(revision.current(), before);
    }

    #[tokio::test]
    async fn advances_schedule_revision_once_for_many_action_deletes() {
        let store = open().await;
        let first = store.seed_action().await;
        let second = store.seed_action().await;
        let revision = store.backend.scheduled_run_revision();
        let before = revision.current();

        store
            .backend
            .commit_changes(&[
                StoreChange::DeleteAction(first.id),
                StoreChange::DeleteAction(second.id),
            ])
            .await
            .unwrap();

        assert_eq!(revision.current(), before + 1);
    }

    #[tokio::test]
    async fn keeps_schedule_revision_when_action_only_saved() {
        let store = open().await;
        let seeded = store.seed_action().await;
        let revision = store.backend.scheduled_run_revision();
        let before = revision.current();

        store
            .backend
            .commit_changes(&[StoreChange::SaveAction(Box::new(seeded.clone()))])
            .await
            .unwrap();

        assert_eq!(revision.current(), before);
    }

    #[tokio::test]
    async fn keeps_schedule_revision_when_action_delete_rolls_back() {
        let store = open().await;
        let seeded = store.seed_action().await;
        let revision = store.backend.scheduled_run_revision();
        let before = revision.current();

        let refused = commit_deleting_action_with_default_queue(&store, &seeded).await;

        assert!(refused.is_err());
        assert_eq!(revision.current(), before);
    }

    #[tokio::test]
    async fn gives_created_overlays_consecutive_positions() {
        let store = open().await;

        store
            .backend
            .commit_changes(&[
                StoreChange::CreateOverlay(Box::new(new_overlay("first"))),
                StoreChange::CreateOverlay(Box::new(new_overlay("second"))),
            ])
            .await
            .unwrap();

        let mut positions: Vec<i64> = store
            .backend
            .overlay_repo()
            .list()
            .await
            .unwrap()
            .iter()
            .map(|overlay| overlay.position)
            .collect();
        positions.sort_unstable();
        assert_eq!(positions, [0, 1]);
    }

    #[tokio::test]
    async fn lands_duplicate_trigger_link_once() {
        let store = open().await;
        let action = store.seed_action().await;
        let trigger = instance();
        let link = || StoreChange::LinkTrigger {
            action: action.id,
            trigger: trigger.id,
        };

        store
            .backend
            .commit_changes(&[
                StoreChange::SaveTrigger(Box::new(trigger.clone())),
                link(),
                link(),
            ])
            .await
            .unwrap();

        let linked = store
            .backend
            .trigger_instance_repo()
            .list_for_action(action.id)
            .await
            .unwrap();
        assert_eq!(linked.len(), 1);
    }

    async fn delete_linked_trigger(store: &Store) -> TriggerInstanceId {
        let action = store.seed_action().await;
        let trigger = instance();
        let repo = store.backend.trigger_instance_repo();
        repo.save(&trigger).await.unwrap();
        repo.link_action(action.id, trigger.id).await.unwrap();
        store
            .backend
            .commit_changes(&[StoreChange::DeleteTrigger(trigger.id)])
            .await
            .unwrap();
        trigger.id
    }

    #[tokio::test]
    async fn trigger_delete_removes_its_links() {
        let store = open().await;

        let trigger = delete_linked_trigger(&store).await;

        let users = store
            .backend
            .trigger_instance_repo()
            .actions_using(trigger)
            .await
            .unwrap();
        assert_eq!(users, []);
    }

    #[tokio::test]
    async fn trigger_delete_removes_linked_trigger() {
        let store = open().await;

        let trigger = delete_linked_trigger(&store).await;

        let stored = store
            .backend
            .trigger_instance_repo()
            .get(trigger)
            .await
            .unwrap();
        assert!(stored.is_none());
    }
}

mod overlay_wiring {
    use super::*;

    #[rstest]
    #[case::actions("actions")]
    #[case::trigger_instances("trigger_instances")]
    #[case::action_trigger_instances("action_trigger_instances")]
    #[tokio::test]
    async fn refused_insert_leaves_nothing_behind(#[case] table: &str) {
        let store = open().await;
        let before = store.row_counts().await;
        store.refuse("INSERT", table).await;

        let failed = store.commit_overlay_wiring(&wiring()).await;

        assert!(failed.is_err());
        assert_eq!(store.row_counts().await, before);
    }

    #[tokio::test]
    async fn commit_advances_catalog_revision_once() {
        let store = open().await;
        let revision = store.backend.catalog_revision();
        let before = revision.current();

        store.commit_overlay_wiring(&wiring()).await.unwrap();

        assert_eq!(revision.current(), before + 1);
    }
}

mod set_all_enabled {
    use super::*;

    #[tokio::test]
    async fn toggles_none_when_list_holds_unknown_trigger() {
        let store = open().await;
        let known = instance();
        let repo = store.backend.trigger_instance_repo();
        repo.save(&known).await.unwrap();

        let failed = repo
            .set_all_enabled(&[known.id, TriggerInstanceId::new()], false)
            .await;

        assert!(
            matches!(failed, Err(StorageError::NotFound { .. })),
            "{failed:?}"
        );
        assert!(repo.get(known.id).await.unwrap().unwrap().enabled);
    }
}

mod clip_with_sources {
    use super::*;

    #[tokio::test]
    async fn save_stores_nothing_when_reference_refused() {
        let store = open().await;
        let blob = store.stored_blob().await;
        let clip = clip();
        store.refuse("INSERT", "media_references").await;
        let clips = store.backend.soundboard_clips_repo();

        let failed = clips
            .save_with_source(&clip, &blob, store.backend.media_repo())
            .await;

        assert!(failed.is_err());
        assert_eq!(clips.get(clip.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn save_refuses_source_missing_from_library() {
        let store = open().await;
        let clip = clip();
        let clips = store.backend.soundboard_clips_repo();
        let unknown = MediaBlobId::from_stored(format!("sha256-{}", "ab".repeat(32))).unwrap();

        let failed = clips
            .save_with_source(&clip, &unknown, store.backend.media_repo())
            .await;

        assert!(
            matches!(failed, Err(StorageError::NotFound { .. })),
            "{failed:?}"
        );
        assert_eq!(clips.get(clip.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn failed_delete_keeps_source_reference() {
        let store = open().await;
        let blob = store.stored_blob().await;
        let clip = clip();
        let clips = store.backend.soundboard_clips_repo();
        let media = store.backend.media_repo();
        clips
            .save_with_source(&clip, &blob, media.clone())
            .await
            .unwrap();
        store.refuse("DELETE", "soundboard_clips").await;

        let failed = clips.delete_with_sources(clip.id, media.clone()).await;

        assert!(failed.is_err());
        assert_eq!(
            media.blob_of(&clip_source_referrer(clip.id)).await.unwrap(),
            Some(blob)
        );
    }

    async fn delete_saved_clip(store: &Store) -> (ClipId, bool) {
        let blob = store.stored_blob().await;
        let clip = clip();
        let clips = store.backend.soundboard_clips_repo();
        let media = store.backend.media_repo();
        clips
            .save_with_source(&clip, &blob, media.clone())
            .await
            .unwrap();
        let deleted = clips.delete_with_sources(clip.id, media).await.unwrap();
        (clip.id, deleted)
    }

    #[tokio::test]
    async fn delete_removes_clip_row() {
        let store = open().await;

        let (clip_id, deleted) = delete_saved_clip(&store).await;

        let stored = store
            .backend
            .soundboard_clips_repo()
            .get(clip_id)
            .await
            .unwrap();
        assert_eq!((deleted, stored), (true, None));
    }

    #[tokio::test]
    async fn delete_releases_source_reference() {
        let store = open().await;

        let (clip_id, _) = delete_saved_clip(&store).await;

        let referenced = store
            .backend
            .media_repo()
            .blob_of(&clip_source_referrer(clip_id))
            .await
            .unwrap();
        assert_eq!(referenced, None);
    }
}
