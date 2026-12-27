#![expect(clippy::panic, clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::{SQLITE_KEY, Tree, files_under, write_file};

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use forge_paths::{
    ASSETS_DIR_NAME, CREDENTIALS_KEY_FILE_NAME, MEDIA_DIR_NAME, OVERLAYS_DIR_NAME, TTS_DIR_NAME,
};
use forge_storage::{CredentialId, CredentialsRepo, DATABASE_FILE_NAME, DataProvider};
use forge_storage_sqlite::{SqliteCredentialsRepo, SqliteDatabaseFileSchema};
use forge_transfer::{
    BUNDLE_EXTENSION, BackupCategory, BundleOrigin, BundleSummary, CancelFlag, Passphrase,
    PublicManifest, RestoreOutcome, ScheduleKey, ScheduledBackupRequest, ScheduledWrite,
    StageRequest, StagedRestore, TransferError, UpdateActivity, apply_pending_restore,
    change_schedule_passphrase, create_schedule_key, read_bundle_summary, record_pending_restore,
    restore_staging_root, stage_full_restore, write_scheduled_backup,
    write_scheduled_backup_cancellable, write_scheduled_backup_unless_unchanged,
};
use rstest::rstest;
use tempfile::TempDir;

const PASSPHRASE: &str = "correct horse battery staple";
const NEW_PASSPHRASE: &str = "incorrect donkey battery clip";
const KEY_BYTES: &[u8] = b"thirty-two bytes of credential k";
const SOURCE_MEDIA: &[u8] = b"scheduled media";
const AGE_SCRYPT_HEADER: &[u8] = b"age-encryption.org/v1\n-> scrypt ";
const AGE_SECRET_KEY_PREFIX: &str = "AGE-SECRET-KEY-";

fn passphrase(text: &str) -> Passphrase {
    Passphrase::new(text.to_owned())
}

struct Source {
    dir: TempDir,
    provider: Arc<dyn DataProvider>,
}

impl Source {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let url = common::database_url(&data);
        let backend = common::open_backend(&data).await;
        let pools = forge_storage_sqlite::connect_pools(&url).await.unwrap();
        SqliteCredentialsRepo::new(pools.clone(), SQLITE_KEY)
            .store(&CredentialId::new("twitch:broadcaster"), "token")
            .await
            .unwrap();
        pools.close().await;
        write_file(&data.join(CREDENTIALS_KEY_FILE_NAME), KEY_BYTES);
        write_file(&data.join(MEDIA_DIR_NAME).join("clip.ogg"), SOURCE_MEDIA);
        write_file(
            &data.join(OVERLAYS_DIR_NAME).join("o.html"),
            b"source overlay",
        );
        write_file(&data.join(TTS_DIR_NAME).join("v.onnx"), b"source voice");
        write_file(&data.join(ASSETS_DIR_NAME).join("a.png"), b"source asset");
        std::fs::create_dir_all(dir.path().join("out")).unwrap();
        Self {
            dir,
            provider: Arc::new(backend),
        }
    }

    fn data_dir(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("out")
    }

    async fn write_to(
        &self,
        folder: PathBuf,
        key: &ScheduleKey,
        categories: Vec<BackupCategory>,
    ) -> Result<PathBuf, TransferError> {
        write_scheduled_backup(ScheduledBackupRequest {
            now: time::OffsetDateTime::now_utc(),
            provider: self.provider.clone(),
            data_dir: self.data_dir(),
            folder,
            key: key.clone(),
            categories,
        })
        .await
    }

    async fn write(&self, key: &ScheduleKey, categories: Vec<BackupCategory>) -> PathBuf {
        self.write_to(self.folder(), key, categories).await.unwrap()
    }
}

async fn stage(
    bundle: &Path,
    data_dir: &Path,
    secret: &str,
) -> Result<StagedRestore, TransferError> {
    stage_full_restore(StageRequest {
        bundle: bundle.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        passphrase: Some(passphrase(secret)),
        database_schema: Arc::new(SqliteDatabaseFileSchema),
    })
    .await
}

async fn public_manifest(bundle: &Path) -> PublicManifest {
    match read_bundle_summary(bundle.to_path_buf()).await.unwrap() {
        BundleSummary::Encrypted(manifest) => *manifest,
        other => panic!("expected an encrypted bundle, got {other:?}"),
    }
}

fn media_only() -> Vec<BackupCategory> {
    vec![BackupCategory::Media]
}

fn plant_target(root: &Path) {
    write_file(&root.join(DATABASE_FILE_NAME), b"target database");
    write_file(&root.join(CREDENTIALS_KEY_FILE_NAME), b"target key");
    write_file(&root.join(MEDIA_DIR_NAME).join("old.ogg"), b"target media");
    write_file(
        &root.join(OVERLAYS_DIR_NAME).join("t.html"),
        b"target overlay",
    );
    write_file(&root.join(TTS_DIR_NAME).join("t.onnx"), b"target voice");
    write_file(&root.join(ASSETS_DIR_NAME).join("t.png"), b"target asset");
}

fn excluded_folders(tree: &Tree) -> Tree {
    tree.iter()
        .filter(|(path, _)| {
            [OVERLAYS_DIR_NAME, TTS_DIR_NAME, ASSETS_DIR_NAME]
                .iter()
                .any(|dir| path.starts_with(&format!("{dir}/")))
        })
        .map(|(path, bytes)| (path.clone(), bytes.clone()))
        .collect()
}

impl Source {
    async fn write_unless(
        &self,
        folder: PathBuf,
        key: &ScheduleKey,
        categories: Vec<BackupCategory>,
        unchanged_since: Option<String>,
    ) -> ScheduledWrite {
        write_scheduled_backup_unless_unchanged(
            ScheduledBackupRequest {
                now: time::OffsetDateTime::now_utc(),
                provider: self.provider.clone(),
                data_dir: self.data_dir(),
                folder,
                key: key.clone(),
                categories,
            },
            unchanged_since,
        )
        .await
        .unwrap()
    }
}

fn fingerprint_of(written: &ScheduledWrite) -> String {
    match written {
        ScheduledWrite::Written { fingerprint, .. } | ScheduledWrite::Unchanged { fingerprint } => {
            fingerprint.clone()
        }
    }
}

fn bundles_in(folder: &Path) -> usize {
    std::fs::read_dir(folder)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(&format!(".{BUNDLE_EXTENSION}"))
        })
        .count()
}

async fn applied_scheduled_restore() -> (TempDir, Tree, PathBuf) {
    let source = Source::new().await;
    let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
    let bundle = source.write(&key, media_only()).await;
    source.provider.shutdown().await;
    let target = tempfile::tempdir().unwrap();
    plant_target(target.path());
    let before = excluded_folders(&files_under(target.path()));
    let staged = stage(&bundle, target.path(), PASSPHRASE).await.unwrap();
    record_pending_restore(target.path(), &staged, UpdateActivity::Idle)
        .await
        .unwrap();

    let outcome = apply_pending_restore(target.path()).unwrap();

    let RestoreOutcome::Applied {
        pre_restore_snapshot,
    } = outcome
    else {
        panic!("expected Applied, got {outcome:?}");
    };
    (target, before, pre_restore_snapshot)
}

mod scheduled_bundle {
    use super::*;

    #[tokio::test]
    async fn stages_only_its_categories() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let bundle = source.write(&key, media_only()).await;
        let target = tempfile::tempdir().unwrap();

        let staged = stage(&bundle, target.path(), PASSPHRASE).await.unwrap();

        let mut staged_files = files_under(&staged.payload_dir());
        staged_files.remove(DATABASE_FILE_NAME);
        let expected: Tree = [
            (CREDENTIALS_KEY_FILE_NAME.to_owned(), KEY_BYTES.to_vec()),
            (format!("{MEDIA_DIR_NAME}/clip.ogg"), SOURCE_MEDIA.to_vec()),
        ]
        .into();
        assert_eq!(staged_files, expected);
        source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn is_named_as_scheduled() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        let bundle = source.write(&key, media_only()).await;

        let name = bundle.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("forge-scheduled-")
                && name.ends_with(&format!(".{BUNDLE_EXTENSION}"))
                && bundle.parent().unwrap() == source.folder(),
            "{}",
            bundle.display()
        );
        source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn manifest_records_scheduled_origin() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        let bundle = source.write(&key, media_only()).await;

        assert_eq!(
            public_manifest(&bundle).await.origin,
            BundleOrigin::Scheduled
        );
        source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn manifest_carries_wrapped_schedule_key() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        let bundle = source.write(&key, media_only()).await;

        let manifest = public_manifest(&bundle).await;
        assert_eq!(
            (
                manifest.encryption.is_wrapped_recipient(),
                manifest.key_fingerprint,
                manifest.wrapped_identity,
            ),
            (true, Some(key.fingerprint()), Some(key.wrapped_identity)),
        );
        source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn refuses_wrong_passphrase_without_staging() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let bundle = source.write(&key, media_only()).await;
        let target = tempfile::tempdir().unwrap();

        let error = stage(&bundle, target.path(), NEW_PASSPHRASE)
            .await
            .unwrap_err();

        assert!(matches!(error, TransferError::WrongPassphrase), "{error:?}");
        assert_eq!(
            files_under(&restore_staging_root(target.path())),
            Tree::new()
        );
        source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn refuses_recipient_as_passphrase() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let bundle = source.write(&key, media_only()).await;
        let target = tempfile::tempdir().unwrap();

        let error = stage(&bundle, target.path(), &key.recipient)
            .await
            .unwrap_err();

        assert!(matches!(error, TransferError::WrongPassphrase), "{error:?}");
        source.provider.shutdown().await;
    }

    #[rstest]
    #[case::nothing_requested(vec![], vec![BackupCategory::Database])]
    #[case::other_categories_requested(
        vec![BackupCategory::Assets, BackupCategory::Media],
        vec![BackupCategory::Database, BackupCategory::Media, BackupCategory::Assets],
    )]
    #[tokio::test]
    async fn records_database_category(
        #[case] requested: Vec<BackupCategory>,
        #[case] recorded: Vec<BackupCategory>,
    ) {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        let bundle = source.write(&key, requested).await;

        assert_eq!(public_manifest(&bundle).await.categories, recorded);
        source.provider.shutdown().await;
    }
}

mod create_schedule_key {
    use super::*;

    #[test]
    fn stores_private_key_only_sealed_by_passphrase() {
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        let sealed = STANDARD.decode(&key.wrapped_identity).unwrap();

        assert!(sealed.starts_with(AGE_SCRYPT_HEADER));
        assert!(!key.recipient.contains(AGE_SECRET_KEY_PREFIX));
        assert!(!String::from_utf8_lossy(&sealed).contains(AGE_SECRET_KEY_PREFIX));
    }

    #[test]
    fn refuses_short_passphrase() {
        let error = create_schedule_key(&passphrase("eleven char")).unwrap_err();

        assert!(matches!(error, TransferError::PassphraseTooShort { .. }));
    }
}

mod change_schedule_passphrase {
    use super::*;

    #[derive(Clone, Copy)]
    enum Written {
        BeforeChange,
        AfterChange,
    }

    struct Changed {
        source: Source,
        old_key: ScheduleKey,
        new_key: ScheduleKey,
        before_change: PathBuf,
        after_change: PathBuf,
    }

    impl Changed {
        async fn new() -> Self {
            let source = Source::new().await;
            let old_key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
            let before_change = source.write(&old_key, media_only()).await;
            let new_key = change_schedule_passphrase(
                &old_key.wrapped_identity,
                &passphrase(PASSPHRASE),
                &passphrase(NEW_PASSPHRASE),
            )
            .unwrap();
            let after_change = source.write(&new_key, media_only()).await;
            Self {
                source,
                old_key,
                new_key,
                before_change,
                after_change,
            }
        }

        fn bundle(&self, written: Written) -> &Path {
            match written {
                Written::BeforeChange => &self.before_change,
                Written::AfterChange => &self.after_change,
            }
        }
    }

    #[rstest]
    #[case::new_bundle_new_passphrase(Written::AfterChange, NEW_PASSPHRASE)]
    #[case::old_bundle_old_passphrase(Written::BeforeChange, PASSPHRASE)]
    #[tokio::test]
    async fn opens_bundle_with_passphrase_it_was_sealed_by(
        #[case] written: Written,
        #[case] secret: &str,
    ) {
        let changed = Changed::new().await;
        let target = tempfile::tempdir().unwrap();

        let staged = stage(changed.bundle(written), target.path(), secret).await;

        assert!(staged.is_ok(), "{:?}", staged.err());
        changed.source.provider.shutdown().await;
    }

    #[rstest]
    #[case::new_bundle_old_passphrase(Written::AfterChange, PASSPHRASE)]
    #[case::old_bundle_new_passphrase(Written::BeforeChange, NEW_PASSPHRASE)]
    #[tokio::test]
    async fn refuses_bundle_sealed_by_other_passphrase(
        #[case] written: Written,
        #[case] secret: &str,
    ) {
        let changed = Changed::new().await;
        let target = tempfile::tempdir().unwrap();

        let error = stage(changed.bundle(written), target.path(), secret)
            .await
            .unwrap_err();

        assert!(matches!(error, TransferError::WrongPassphrase), "{error:?}");
        changed.source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn changes_recipient() {
        let changed = Changed::new().await;

        assert_ne!(changed.new_key.recipient, changed.old_key.recipient);
        changed.source.provider.shutdown().await;
    }

    #[test]
    fn refuses_wrong_current_passphrase() {
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        let error = change_schedule_passphrase(
            &key.wrapped_identity,
            &passphrase(NEW_PASSPHRASE),
            &passphrase(NEW_PASSPHRASE),
        )
        .unwrap_err();

        assert!(matches!(error, TransferError::WrongPassphrase), "{error:?}");
    }

    #[test]
    fn refuses_short_replacement() {
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        let error = change_schedule_passphrase(
            &key.wrapped_identity,
            &passphrase(PASSPHRASE),
            &passphrase("eleven char"),
        )
        .unwrap_err();

        assert!(
            matches!(error, TransferError::PassphraseTooShort { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn reports_damaged_when_stored_key_unreadable() {
        let error = change_schedule_passphrase(
            "not base64 !",
            &passphrase(PASSPHRASE),
            &passphrase(NEW_PASSPHRASE),
        )
        .unwrap_err();

        assert!(matches!(error, TransferError::Damaged { .. }), "{error:?}");
    }
}

mod write_scheduled_backup {
    use super::*;

    #[tokio::test]
    async fn fails_without_creating_missing_destination() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let missing = source.dir.path().join("unplugged-drive").join("backups");

        let result = source.write_to(missing.clone(), &key, media_only()).await;

        assert!(matches!(result, Err(TransferError::Io(_))), "{result:?}");
        assert!(!missing.parent().unwrap().exists());
        source.provider.shutdown().await;
    }
}

mod scheduled_restore {
    use super::*;

    #[tokio::test]
    async fn leaves_excluded_categories_untouched() {
        let (target, before, _) = applied_scheduled_restore().await;

        assert_eq!(excluded_folders(&files_under(target.path())), before);
    }

    #[tokio::test]
    async fn places_included_category() {
        let (target, _, _) = applied_scheduled_restore().await;

        assert_eq!(
            files_under(target.path()).get(&format!("{MEDIA_DIR_NAME}/clip.ogg")),
            Some(&SOURCE_MEDIA.to_vec())
        );
    }

    #[tokio::test]
    async fn keeps_excluded_categories_out_of_pre_restore_snapshot() {
        let (_target, _, snapshot) = applied_scheduled_restore().await;

        assert_eq!(excluded_folders(&files_under(&snapshot)), Tree::new());
    }
}

async fn baseline_fingerprint(source: &Source, key: &ScheduleKey) -> String {
    fingerprint_of(
        &source
            .write_unless(source.folder(), key, media_only(), None)
            .await,
    )
}

mod unless_unchanged {
    use super::*;

    #[derive(Clone, Copy)]
    enum Change {
        OtherKey,
        OtherFolder,
        MoreCategories,
    }

    #[tokio::test]
    async fn writes_nothing_when_fingerprint_matches() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let baseline = baseline_fingerprint(&source, &key).await;

        let second = source
            .write_unless(source.folder(), &key, media_only(), Some(baseline.clone()))
            .await;

        assert_eq!(
            (second, bundles_in(&source.folder())),
            (
                ScheduledWrite::Unchanged {
                    fingerprint: baseline
                },
                1
            )
        );
        source.provider.shutdown().await;
    }

    #[rstest]
    #[case::other_key(Change::OtherKey)]
    #[case::other_folder(Change::OtherFolder)]
    #[case::more_categories(Change::MoreCategories)]
    #[tokio::test]
    async fn writes_bundle_when_request_changes(#[case] change: Change) {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let baseline = baseline_fingerprint(&source, &key).await;
        let other_key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let other_folder = source.dir.path().join("other-out");
        std::fs::create_dir_all(&other_folder).unwrap();
        let (folder, key, categories) = match change {
            Change::OtherKey => (source.folder(), &other_key, media_only()),
            Change::OtherFolder => (other_folder, &key, media_only()),
            Change::MoreCategories => (
                source.folder(),
                &key,
                vec![BackupCategory::Media, BackupCategory::Overlays],
            ),
        };

        let written = source
            .write_unless(folder, key, categories, Some(baseline))
            .await;

        assert!(
            matches!(written, ScheduledWrite::Written { .. }),
            "{written:?}"
        );
        source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn writes_bundle_when_included_file_edited() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let baseline = baseline_fingerprint(&source, &key).await;
        write_file(
            &source.data_dir().join(MEDIA_DIR_NAME).join("clip.ogg"),
            b"edited media",
        );

        let written = source
            .write_unless(source.folder(), &key, media_only(), Some(baseline))
            .await;

        assert!(
            matches!(written, ScheduledWrite::Written { .. }),
            "{written:?}"
        );
        source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn ignores_edit_in_excluded_category() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let baseline = baseline_fingerprint(&source, &key).await;
        write_file(
            &source.data_dir().join(OVERLAYS_DIR_NAME).join("o.html"),
            b"edited overlay",
        );

        let written = source
            .write_unless(source.folder(), &key, media_only(), Some(baseline))
            .await;

        assert!(
            matches!(written, ScheduledWrite::Unchanged { .. }),
            "{written:?}"
        );
        source.provider.shutdown().await;
    }
}

async fn cancelled_write(source: &Source) -> Result<ScheduledWrite, TransferError> {
    let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
    let cancel = CancelFlag::new();
    cancel.raise();
    write_scheduled_backup_cancellable(
        ScheduledBackupRequest {
            now: time::OffsetDateTime::now_utc(),
            provider: source.provider.clone(),
            data_dir: source.data_dir(),
            folder: source.folder(),
            key,
            categories: media_only(),
        },
        None,
        cancel,
    )
    .await
}

mod cancellable {
    use super::*;

    #[tokio::test]
    async fn reports_interrupted_when_cancelled() {
        let source = Source::new().await;

        let result = cancelled_write(&source).await;

        assert!(
            matches!(result, Err(TransferError::Interrupted { .. })),
            "{result:?}"
        );
        source.provider.shutdown().await;
    }

    #[tokio::test]
    async fn leaves_no_file_when_cancelled() {
        let source = Source::new().await;

        cancelled_write(&source).await.unwrap_err();

        assert_eq!(
            (
                files_under(&source.folder()),
                files_under(&source.data_dir().join(forge_paths::BACKUPS_DIR_NAME)),
            ),
            (Tree::new(), Tree::new())
        );
        source.provider.shutdown().await;
    }
}
