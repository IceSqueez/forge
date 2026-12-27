#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::{empty_documents, entry, file_named_anywhere, sha256_hex};

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_overlay::{OverlayError, OverlayKindRegistry, register_builtin_kinds};
use forge_paths::OVERLAYS_DIR_NAME;
use forge_registry::{SubActionRegistry, TriggerRegistry};
use forge_storage::{
    DATABASE_FILE_NAME, DataProvider, EXPECTED_SCHEMA_VERSION, MediaBlobId, MediaFormat,
    clip_source_referrer,
};
use forge_storage::{OverlayDefinition, OverlayId};
use forge_transfer::{
    ActionDocument, BUNDLE_FORMAT_VERSION, BundleKind, ClipDocument, ClipSourceDocument,
    ClosureRegistries, ContentEntry, MANIFEST_ENTRY_NAME, MediaDocument, OverlayDocument,
    OverlayFileDocument, PACK_DOCUMENTS_VERSION, PackDocuments, PackImportOutcome, PackImportPlan,
    PackImportRequest, PackItemKey, PackItemKind, PackManifest, PackResolution, QueueDocument,
    StagedPack, TransferError, TriggerDocument, apply_pack_import, backups_dir,
    load_pack_inventory, pack_staging_root, plan_pack_import, stage_pack,
};
use forge_types::{
    ActionId, ClipId, ExecutionMode, PermissionRung, QueueId, TriggerInstanceId, Variant,
};
use rstest::rstest;
use sqlx::Connection;
use tempfile::TempDir;
use time::OffsetDateTime;

const DOCUMENTS_ENTRY: &str = "pack/documents.json";
const MEDIA_FILE: &str = "pack/media/0";
const OVERLAY_FILE: &str = "pack/overlays/0/payload.css";
const ESCAPE_NAME: &str = "escape.css";
const LOCAL_OGG: &[u8] = b"OggS\x00\x02\x00\x00local sound";
const PACK_OGG: &[u8] = b"OggS\x00\x02\x00\x00pack sound";
const CHAT_KIND: &str = "overlay.chat";
const UNSHIPPED_KIND: &str = "overlay.vendor_unshipped";
const POSITION_KEY: &str = "position";
const KNOWN_POSITION: &str = "top";
const UNKNOWN_POSITION: &str = "middle";
const PACKED_OVERLAY_NAME: &str = "Packed chat";

struct Store {
    dir: TempDir,
    provider: Arc<dyn DataProvider>,
}

impl Store {
    async fn open() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let backend = common::open_backend(dir.path()).await;
        Self {
            dir,
            provider: Arc::new(backend),
        }
    }

    fn data_dir(&self) -> &Path {
        self.dir.path()
    }

    async fn stage(&self, bundle: PathBuf) -> StagedPack {
        stage_pack(bundle, self.data_dir().to_path_buf())
            .await
            .unwrap()
    }

    async fn plan(&self, staged: &StagedPack) -> Result<PackImportPlan, TransferError> {
        let registries = Registries::builtin();
        let inventory = load_pack_inventory(self.provider.as_ref()).await?;
        plan_pack_import(staged, &inventory, registries.closure())
    }

    async fn apply(
        &self,
        staged: &StagedPack,
        plan: PackImportPlan,
    ) -> Result<PackImportOutcome, TransferError> {
        let registries = Registries::builtin();
        apply_pack_import(PackImportRequest {
            provider: Arc::clone(&self.provider),
            registries: registries.closure(),
            staged,
            plan,
            data_dir: self.data_dir().to_path_buf(),
            overlay_root: self.data_dir().join(OVERLAYS_DIR_NAME),
        })
        .await
    }

    async fn import(&self, bundle: PathBuf) -> Result<PackImportOutcome, TransferError> {
        let staged = stage_pack(bundle, self.data_dir().to_path_buf()).await?;
        let plan = self.plan(&staged).await?;
        self.apply(&staged, plan).await
    }

    async fn overlay(&self, id: &OverlayId) -> Option<OverlayDefinition> {
        self.provider.overlay_repo().get(id).await.unwrap()
    }

    async fn refuse_overlay_inserts(&self) {
        let mut connection = sqlx::SqliteConnection::connect(&format!(
            "sqlite://{}",
            self.data_dir().join(DATABASE_FILE_NAME).display()
        ))
        .await
        .unwrap();
        sqlx::query(
            "CREATE TRIGGER refuse_overlays BEFORE INSERT ON overlays \
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .execute(&mut connection)
        .await
        .unwrap();
    }

    fn safety_snapshots(&self) -> usize {
        std::fs::read_dir(backups_dir(self.data_dir()))
            .map(|entries| entries.count())
            .unwrap_or(0)
    }
}

struct Registries {
    sub_actions: SubActionRegistry,
    triggers: TriggerRegistry,
    overlays: OverlayKindRegistry,
}

impl Registries {
    fn builtin() -> Self {
        let mut overlays = OverlayKindRegistry::new();
        register_builtin_kinds(&mut overlays).unwrap();
        Self {
            sub_actions: SubActionRegistry::new(),
            triggers: TriggerRegistry::new(),
            overlays,
        }
    }

    fn closure(&self) -> ClosureRegistries<'_> {
        ClosureRegistries {
            sub_actions: &self.sub_actions,
            triggers: &self.triggers,
            overlays: &self.overlays,
        }
    }
}

fn current_schema(kind_id: &str) -> u32 {
    Registries::builtin()
        .overlays
        .get(kind_id)
        .unwrap()
        .config_schema_version()
}

const PENDING_IMPORT_MARKER: &str = ".forge-import-pending";

fn manifest(contents: Vec<ContentEntry>) -> Vec<u8> {
    serde_json::to_vec(&PackManifest {
        format_version: BUNDLE_FORMAT_VERSION,
        kind: BundleKind::Pack,
        forge_version: "0.0.0".to_owned(),
        schema_version: EXPECTED_SCHEMA_VERSION,
        created_at: OffsetDateTime::UNIX_EPOCH,
        name: "Untrusted".to_owned(),
        author: String::new(),
        description: String::new(),
        required_integrations: Vec::new(),
        external_references: Vec::new(),
        unresolved_references: Vec::new(),
        unknown_kinds: Vec::new(),
        contents,
    })
    .unwrap()
}

fn bundle_at(dir: &Path, documents_json: &[u8], files: &[(&str, &[u8])]) -> PathBuf {
    let mut contents = vec![entry(DOCUMENTS_ENTRY, documents_json)];
    contents.extend(files.iter().map(|(path, bytes)| entry(path, bytes)));
    let manifest = manifest(contents);
    let mut entries = vec![
        (MANIFEST_ENTRY_NAME, manifest.as_slice()),
        (DOCUMENTS_ENTRY, documents_json),
    ];
    entries.extend_from_slice(files);
    common::write_bundle_file(dir, &entries)
}

fn bundle(dir: &Path, documents: &PackDocuments, files: &[(&str, &[u8])]) -> PathBuf {
    bundle_at(dir, &serde_json::to_vec(documents).unwrap(), files)
}

fn overlay_carrying(name: &str) -> OverlayDocument {
    common::overlay_carrying("pack-overlay", OVERLAY_FILE, name)
}

fn media_claiming(id: &str) -> MediaDocument {
    MediaDocument {
        id: id.to_owned(),
        label: "ding.ogg".to_owned(),
        format: MediaFormat::Ogg,
        file: MEDIA_FILE.to_owned(),
    }
}

fn clip_on_media(media_id: &str) -> ClipDocument {
    ClipDocument {
        id: ClipId::new(),
        name: "Packed clip".to_owned(),
        volume: 1.0,
        category: String::new(),
        loop_playback: false,
        duration_secs: None,
        builtin_id: None,
        source: ClipSourceDocument::Media {
            media_id: media_id.to_owned(),
        },
    }
}

fn chat_overlay(id: &str, position: &str, schema: u32) -> OverlayDocument {
    OverlayDocument {
        id: id.to_owned(),
        display_name: PACKED_OVERLAY_NAME.to_owned(),
        kind_id: CHAT_KIND.to_owned(),
        enabled: true,
        position: 0,
        config: [(
            POSITION_KEY.to_owned(),
            Variant::String(position.to_owned()),
        )]
        .into(),
        config_schema_version: schema,
        source_overrides: Vec::new(),
        files: Vec::new(),
    }
}

fn carrying_overlay(overlay: OverlayDocument) -> PackDocuments {
    PackDocuments {
        overlays: vec![overlay],
        ..empty_documents()
    }
}

const PAYLOAD_NAME: &str = "payload.css";

fn alert_action(queue_id: QueueId, trigger_ids: Vec<TriggerInstanceId>) -> ActionDocument {
    ActionDocument {
        id: ActionId::new(),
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

async fn staging_refusal(documents: PackDocuments) -> TransferError {
    let dir = tempfile::tempdir().unwrap();
    let path = bundle(dir.path(), &documents, &[]);
    stage_pack(path, dir.path().to_path_buf())
        .await
        .unwrap_err()
}

async fn plan_for(overlay: OverlayDocument) -> Result<PackImportPlan, TransferError> {
    let store = Store::open().await;
    let staged = store
        .stage(bundle(store.data_dir(), &carrying_overlay(overlay), &[]))
        .await;
    store.plan(&staged).await
}

mod import {
    use super::*;

    #[rstest]
    #[case::parent(|_: &Path| format!("../{ESCAPE_NAME}"))]
    #[case::double_parent(|_: &Path| format!("../../{ESCAPE_NAME}"))]
    #[case::nested_parent(|_: &Path| format!("nested/../../{ESCAPE_NAME}"))]
    #[case::dot_slash(|_: &Path| format!("./{ESCAPE_NAME}"))]
    #[case::backslash_parent(|_: &Path| format!("..\\{ESCAPE_NAME}"))]
    #[case::drive_prefix(|_: &Path| format!("c:{ESCAPE_NAME}"))]
    #[case::absolute(|outside: &Path| outside.join(ESCAPE_NAME).display().to_string())]
    #[case::dot_dot(|_: &Path| "..".to_owned())]
    #[tokio::test]
    async fn refuses_escaping_overlay_file_name_leaving_nothing(
        #[case] name_in: fn(&Path) -> String,
    ) {
        let outside = tempfile::tempdir().unwrap();
        let store = Store::open().await;
        let documents = PackDocuments {
            overlays: vec![overlay_carrying(&name_in(outside.path()))],
            ..empty_documents()
        };
        let path = bundle(store.data_dir(), &documents, &[(OVERLAY_FILE, b"x")]);

        let refused = store.import(path).await;

        assert!(
            matches!(refused, Err(TransferError::UnsafeEntry { .. })),
            "{refused:?}"
        );
        assert!(
            store
                .provider
                .overlay_repo()
                .list()
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            !file_named_anywhere(store.data_dir(), ESCAPE_NAME)
                && !file_named_anywhere(outside.path(), ESCAPE_NAME)
        );
    }

    #[tokio::test]
    async fn gives_clip_own_blob_when_media_claims_local_id() {
        let store = Store::open().await;
        let media = store.provider.media_repo();
        let local = media
            .store("local.ogg", LOCAL_OGG.to_vec())
            .await
            .unwrap()
            .id;
        let clip = clip_on_media(local.as_str());
        let documents = PackDocuments {
            media: vec![media_claiming(local.as_str())],
            clips: vec![clip.clone()],
            ..empty_documents()
        };
        let path = bundle(store.data_dir(), &documents, &[(MEDIA_FILE, PACK_OGG)]);

        store.import(path).await.unwrap();

        let clip_blob = media
            .blob_of(&clip_source_referrer(clip.id))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (clip_blob != local, media.read(&clip_blob).await.unwrap()),
            (true, PACK_OGG.to_vec())
        );
    }

    #[tokio::test]
    async fn keeps_local_blob_when_media_claims_its_id() {
        let store = Store::open().await;
        let media = store.provider.media_repo();
        let local = media
            .store("local.ogg", LOCAL_OGG.to_vec())
            .await
            .unwrap()
            .id;
        let documents = PackDocuments {
            media: vec![media_claiming(local.as_str())],
            clips: vec![clip_on_media(local.as_str())],
            ..empty_documents()
        };
        let path = bundle(store.data_dir(), &documents, &[(MEDIA_FILE, PACK_OGG)]);

        store.import(path).await.unwrap();

        assert_eq!(media.read(&local).await.unwrap(), LOCAL_OGG);
    }

    #[tokio::test]
    async fn never_stores_media_under_mismatched_claimed_id() {
        let store = Store::open().await;
        let claimed = MediaBlobId::from_digest(&[0xab; 32]);
        let clip = clip_on_media(claimed.as_str());
        let documents = PackDocuments {
            media: vec![media_claiming(claimed.as_str())],
            clips: vec![clip.clone()],
            ..empty_documents()
        };
        let path = bundle(store.data_dir(), &documents, &[(MEDIA_FILE, PACK_OGG)]);

        store.import(path).await.unwrap();

        let media = store.provider.media_repo();
        let clip_blob = media.blob_of(&clip_source_referrer(clip.id)).await.unwrap();
        assert_eq!(
            (
                media.get(&claimed).await.unwrap(),
                clip_blob.map(|id| id.as_str() != claimed.as_str())
            ),
            (None, Some(true))
        );
    }

    #[tokio::test]
    async fn bumps_catalog_revision_once() {
        let store = Store::open().await;
        let queue_id = QueueId::new();
        let trigger_id = TriggerInstanceId::new();
        let documents = PackDocuments {
            queues: vec![QueueDocument {
                id: queue_id,
                name: "Packed".to_owned(),
                description: String::new(),
                concurrency: 1,
            }],
            triggers: vec![TriggerDocument {
                id: trigger_id,
                kind_id: "twitch.follow".to_owned(),
                name: "follow".to_owned(),
                overrides: Default::default(),
                enabled: true,
                user_defined: true,
                platform_scope: Default::default(),
                cooldown_secs: 0,
                cooldown_global: true,
                permission_rung: PermissionRung::Everyone,
            }],
            actions: vec![alert_action(queue_id, vec![trigger_id])],
            ..empty_documents()
        };
        let path = bundle(store.data_dir(), &documents, &[]);
        let revision = store.provider.catalog_revision();
        let before = revision.current();

        store.import(path).await.unwrap();

        assert_eq!(revision.current(), before + 1);
    }

    #[tokio::test]
    async fn keeps_overlay_folder_without_pending_marker() {
        let store = Store::open().await;
        let documents = PackDocuments {
            overlays: vec![overlay_carrying(PAYLOAD_NAME)],
            ..empty_documents()
        };
        let path = bundle(store.data_dir(), &documents, &[(OVERLAY_FILE, b"body {}")]);

        store.import(path).await.unwrap();

        let overlays = store.data_dir().join(OVERLAYS_DIR_NAME);
        assert_eq!(
            (
                file_named_anywhere(&overlays, PAYLOAD_NAME),
                file_named_anywhere(&overlays, PENDING_IMPORT_MARKER)
            ),
            (true, false)
        );
    }

    #[tokio::test]
    async fn gives_same_named_overlays_distinct_ids() {
        let store = Store::open().await;
        let twin = |id: &str| OverlayDocument {
            id: id.to_owned(),
            display_name: "Twin".to_owned(),
            files: Vec::new(),
            source_overrides: Vec::new(),
            ..overlay_carrying(PAYLOAD_NAME)
        };
        let documents = PackDocuments {
            overlays: vec![twin("first"), twin("second")],
            ..empty_documents()
        };
        let path = bundle(store.data_dir(), &documents, &[]);

        store.import(path).await.unwrap();

        let mut ids: Vec<String> = store
            .provider
            .overlay_repo()
            .list()
            .await
            .unwrap()
            .iter()
            .map(|overlay| overlay.id.as_str().to_owned())
            .collect();
        ids.sort();
        assert_eq!(ids, ["twin", "twin-2"]);
    }

    #[tokio::test]
    async fn ignores_retired_queue_alert_role() {
        let store = Store::open().await;
        let queue_id = QueueId::new();
        let documents = PackDocuments {
            queues: vec![QueueDocument {
                id: queue_id,
                name: "Stream alerts".to_owned(),
                description: String::new(),
                concurrency: 1,
            }],
            actions: vec![alert_action(queue_id, Vec::new())],
            ..empty_documents()
        };
        let mut json = serde_json::to_value(&documents).unwrap();
        json["queues"][0]["role"] = serde_json::json!("overlay_alerts");
        let path = bundle_at(store.data_dir(), &serde_json::to_vec(&json).unwrap(), &[]);

        store.import(path).await.unwrap();

        let landed = store.provider.queue_repo().get(queue_id).await.unwrap();
        assert_eq!(
            landed.map(|queue| queue.name),
            Some("Stream alerts".to_owned())
        );
    }
}

mod stage {
    use super::*;

    #[tokio::test]
    async fn refuses_entry_climbing_out_of_pack() {
        let store = Store::open().await;
        let climbing = format!("pack/overlays/0/../../../{ESCAPE_NAME}");
        let path = bundle(store.data_dir(), &empty_documents(), &[(&climbing, b"x")]);

        let refused = stage_pack(path, store.data_dir().to_path_buf()).await;

        assert!(
            matches!(refused, Err(TransferError::UnsafeEntry { .. })),
            "{refused:?}"
        );
        assert!(!file_named_anywhere(store.data_dir(), ESCAPE_NAME));
        let leftovers = std::fs::read_dir(pack_staging_root(store.data_dir()))
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(leftovers, 0);
    }

    #[tokio::test]
    async fn refuses_newer_documents_format() {
        let refused = staging_refusal(PackDocuments {
            version: PACK_DOCUMENTS_VERSION + 1,
            ..empty_documents()
        })
        .await;

        assert!(
            matches!(
                refused,
                TransferError::NewerPackDocuments { found, supported }
                    if found == PACK_DOCUMENTS_VERSION + 1 && supported == PACK_DOCUMENTS_VERSION
            ),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn refuses_media_missing_from_archive() {
        let carried = MediaBlobId::from_digest(&[0xcd; 32]);

        let refused = staging_refusal(PackDocuments {
            media: vec![media_claiming(carried.as_str())],
            ..empty_documents()
        })
        .await;

        assert!(
            matches!(&refused, TransferError::ContentsMismatch { path } if path == MEDIA_FILE),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn refuses_file_aliasing_documents_entry() {
        let refused = staging_refusal(PackDocuments {
            overlays: vec![OverlayDocument {
                files: vec![OverlayFileDocument {
                    name: "page.css".to_owned(),
                    file: DOCUMENTS_ENTRY.to_owned(),
                }],
                ..overlay_carrying("page.css")
            }],
            ..empty_documents()
        })
        .await;

        assert!(
            matches!(&refused, TransferError::ContentsMismatch { path } if path == DOCUMENTS_ENTRY),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn reports_damaged_when_clip_uses_uncarried_media() {
        let carried = MediaBlobId::from_digest(&[0xcd; 32]);

        let refused = staging_refusal(PackDocuments {
            clips: vec![clip_on_media(carried.as_str())],
            ..empty_documents()
        })
        .await;

        assert!(
            matches!(refused, TransferError::Damaged { .. }),
            "{refused:?}"
        );
    }
}

mod plan {
    use super::*;

    #[tokio::test]
    async fn accepts_valid_overlay_settings() {
        let planned = plan_for(chat_overlay(
            "valid",
            KNOWN_POSITION,
            current_schema(CHAT_KIND),
        ))
        .await;

        assert!(planned.is_ok(), "{planned:?}");
    }

    #[tokio::test]
    async fn refuses_unknown_choice_at_current_schema() {
        let planned = plan_for(chat_overlay(
            "current",
            UNKNOWN_POSITION,
            current_schema(CHAT_KIND),
        ))
        .await;

        assert!(
            matches!(
                &planned,
                Err(TransferError::InvalidOverlayConfig {
                    overlay,
                    source: OverlayError::UnknownChoice { key, value },
                }) if overlay == PACKED_OVERLAY_NAME && key == POSITION_KEY && value == UNKNOWN_POSITION
            ),
            "{planned:?}"
        );
    }

    #[tokio::test]
    async fn refuses_unshipped_overlay_kind() {
        let planned = plan_for(OverlayDocument {
            kind_id: UNSHIPPED_KIND.to_owned(),
            ..chat_overlay("unshipped", KNOWN_POSITION, current_schema(CHAT_KIND))
        })
        .await;

        assert!(
            matches!(
                &planned,
                Err(TransferError::InvalidOverlayConfig {
                    source: OverlayError::UnknownKind(kind),
                    ..
                }) if kind == UNSHIPPED_KIND
            ),
            "{planned:?}"
        );
    }
}

mod apply {
    use super::*;

    #[tokio::test]
    async fn writes_nothing_without_snapshot_when_overlay_invalid() {
        let store = Store::open().await;
        let current = current_schema(CHAT_KIND);
        let local = store
            .provider
            .overlay_repo()
            .create("Local chat", CHAT_KIND, current)
            .await
            .unwrap();
        let id = local.id.as_str();
        let valid = store
            .stage(bundle(
                store.data_dir(),
                &carrying_overlay(chat_overlay(id, KNOWN_POSITION, current)),
                &[],
            ))
            .await;
        let mut plan = store.plan(&valid).await.unwrap();
        plan.set_resolution(
            &PackItemKey {
                kind: PackItemKind::Overlay,
                id: id.to_owned(),
            },
            PackResolution::Replace,
        )
        .unwrap();
        let invalid = store
            .stage(bundle(
                store.data_dir(),
                &carrying_overlay(chat_overlay(id, UNKNOWN_POSITION, current)),
                &[],
            ))
            .await;

        let refused = store.apply(&invalid, plan).await;

        assert!(
            matches!(refused, Err(TransferError::InvalidOverlayConfig { .. })),
            "{refused:?}"
        );
        assert_eq!(
            (store.overlay(&local.id).await, store.safety_snapshots()),
            (Some(local), 0)
        );
    }
}

mod rollback {
    use super::*;

    async fn failed_import() -> (Store, Result<PackImportOutcome, TransferError>) {
        let store = Store::open().await;
        store.refuse_overlay_inserts().await;
        let media_id = format!("sha256-{}", sha256_hex(PACK_OGG));
        let documents = PackDocuments {
            media: vec![media_claiming(&media_id)],
            clips: vec![clip_on_media(&media_id)],
            overlays: vec![overlay_carrying(PAYLOAD_NAME)],
            ..empty_documents()
        };
        let path = bundle(
            store.data_dir(),
            &documents,
            &[(MEDIA_FILE, PACK_OGG), (OVERLAY_FILE, b"body {}")],
        );
        let failed = store.import(path).await;
        (store, failed)
    }

    #[tokio::test]
    async fn completes_when_commit_fails() {
        let (_store, failed) = failed_import().await;

        assert!(
            matches!(&failed, Err(e) if !matches!(e, TransferError::PackRollbackIncomplete { .. })),
            "{failed:?}"
        );
    }

    #[tokio::test]
    async fn leaves_overlays_folder_empty() {
        let (store, _) = failed_import().await;

        let leftovers = std::fs::read_dir(store.data_dir().join(OVERLAYS_DIR_NAME))
            .map(Iterator::count)
            .unwrap_or(0);
        assert_eq!(leftovers, 0);
    }

    #[tokio::test]
    async fn removes_placed_media() {
        let (store, _) = failed_import().await;

        assert_eq!(store.provider.media_repo().list().await.unwrap(), []);
    }

    #[tokio::test]
    async fn removes_placed_clips() {
        let (store, _) = failed_import().await;

        assert_eq!(
            store.provider.soundboard_clips_repo().list().await.unwrap(),
            []
        );
    }
}
