#![expect(clippy::panic, clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::{files_under, write_bundle_file};

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use age::secrecy::SecretString;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use forge_paths::MEDIA_DIR_NAME;
use forge_storage::{DATABASE_FILE_NAME, DataProvider};
use forge_storage_sqlite::SqliteDatabaseFileSchema;
use forge_transfer::{
    BackupCategory, BundleSummary, ENCRYPTED_PAYLOAD_ENTRY_NAME, EncryptionScheme,
    MANIFEST_ENTRY_NAME, Passphrase, ScheduleKey, ScheduledBackupRequest, StageRequest,
    StagedRestore, TransferError, create_schedule_key, read_bundle_summary, renew_schedule_key,
    stage_full_restore, write_scheduled_backup,
};
use rstest::rstest;
use tempfile::TempDir;

const PASSPHRASE: &str = "correct horse battery staple";
const WRONG_PASSPHRASE: &str = "incorrect donkey battery clip";
const WEAK_PASSPHRASE: &str = "eleven char";
const CLASSIC_BUNDLE: &[u8] =
    include_bytes!("fixtures/classic_scheduled_backup/scheduled.forgebundle");
const CLASSIC_KEY: &str = include_str!("fixtures/classic_scheduled_backup/schedule_key.json");
const WEAK_CLASSIC_KEY: &str =
    include_str!("fixtures/classic_scheduled_backup/weak_schedule_key.json");
const CLASSIC_MEDIA: &[u8] = b"scheduled media";
const POST_QUANTUM_RECIPIENT_PREFIX: &str = "age1pq1";
const SECRET_KEY_PREFIX: &str = "AGE-SECRET-KEY-";
const CHEAP_WORK_FACTOR: u8 = 2;

fn passphrase(text: &str) -> Passphrase {
    Passphrase::new(text.to_owned())
}

fn classic_key() -> ScheduleKey {
    ScheduleKey::decode(CLASSIC_KEY).unwrap()
}

fn classic_bundle(dir: &Path) -> PathBuf {
    let path = dir.join("classic.forgebundle");
    std::fs::write(&path, CLASSIC_BUNDLE).unwrap();
    path
}

async fn stage(bundle: &Path, secret: &str) -> Result<(TempDir, StagedRestore), TransferError> {
    let target = tempfile::tempdir().unwrap();
    let staged = stage_full_restore(StageRequest {
        bundle: bundle.to_path_buf(),
        data_dir: target.path().to_path_buf(),
        passphrase: Some(passphrase(secret)),
        database_schema: Arc::new(SqliteDatabaseFileSchema),
    })
    .await?;
    Ok((target, staged))
}

struct Source {
    dir: TempDir,
    provider: Arc<dyn DataProvider>,
}

impl Source {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        common::write_file(&data.join(MEDIA_DIR_NAME).join("clip.ogg"), CLASSIC_MEDIA);
        std::fs::create_dir_all(dir.path().join("out")).unwrap();
        let provider: Arc<dyn DataProvider> = Arc::new(common::open_backend(&data).await);
        Self { dir, provider }
    }

    async fn write(&self, key: &ScheduleKey) -> PathBuf {
        write_scheduled_backup(ScheduledBackupRequest {
            now: time::OffsetDateTime::now_utc(),
            provider: self.provider.clone(),
            data_dir: self.dir.path().join("data"),
            folder: self.dir.path().join("out"),
            key: key.clone(),
            categories: vec![BackupCategory::Media],
        })
        .await
        .unwrap()
    }
}

fn with_wrapped_identity(bundle: &Path, wrapped: &str, dir: &Path) -> PathBuf {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(
        std::fs::File::open(bundle).unwrap(),
    ));
    let mut manifest = Vec::new();
    let mut payload = Vec::new();
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        let name = entry.path().unwrap().to_string_lossy().into_owned();
        let sink = match name.as_str() {
            MANIFEST_ENTRY_NAME => &mut manifest,
            ENCRYPTED_PAYLOAD_ENTRY_NAME => &mut payload,
            other => panic!("unexpected bundle entry {other}"),
        };
        entry.read_to_end(sink).unwrap();
    }
    let mut public: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    public["wrapped_identity"] = serde_json::Value::String(wrapped.to_owned());
    let manifest = serde_json::to_vec(&public).unwrap();
    write_bundle_file(
        dir,
        &[
            (MANIFEST_ENTRY_NAME, &manifest),
            (ENCRYPTED_PAYLOAD_ENTRY_NAME, &payload),
        ],
    )
}

fn sealed_by_passphrase(plaintext: &[u8], secret: &str) -> String {
    let mut recipient = age::scrypt::Recipient::new(SecretString::from(secret.to_owned()));
    recipient.set_work_factor(CHEAP_WORK_FACTOR);
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
            .unwrap();
    let mut writer = encryptor.wrap_output(Vec::new()).unwrap();
    writer.write_all(plaintext).unwrap();
    STANDARD.encode(writer.finish().unwrap())
}

mod classic_key {
    use super::*;

    #[tokio::test]
    async fn bundle_restores_with_passphrase() {
        let dir = tempfile::tempdir().unwrap();

        let (_target, staged) = stage(&classic_bundle(dir.path()), PASSPHRASE)
            .await
            .unwrap();

        let mut staged_files = files_under(&staged.payload_dir());
        staged_files.remove(DATABASE_FILE_NAME);
        assert_eq!(
            staged_files,
            [(format!("{MEDIA_DIR_NAME}/clip.ogg"), CLASSIC_MEDIA.to_vec())].into()
        );
    }

    #[tokio::test]
    async fn bundle_refuses_wrong_passphrase() {
        let dir = tempfile::tempdir().unwrap();

        let error = stage(&classic_bundle(dir.path()), WRONG_PASSPHRASE)
            .await
            .unwrap_err();

        assert!(matches!(error, TransferError::WrongPassphrase), "{error:?}");
    }
}

mod scheduled_bundle {
    use super::*;

    #[tokio::test]
    async fn labels_post_quantum_scheme() {
        let source = Source::new().await;
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let bundle = source.write(&key).await;

        let summary = read_bundle_summary(bundle).await.unwrap();

        let BundleSummary::Encrypted(manifest) = summary else {
            panic!("expected an encrypted bundle, got {summary:?}");
        };
        assert_eq!(manifest.encryption, EncryptionScheme::age_pq_wrapped());
        source.provider.shutdown().await;
    }
}

mod create_schedule_key {
    use super::*;

    #[test]
    fn uses_post_quantum_recipient() {
        let key = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        assert!(
            key.recipient.starts_with(POST_QUANTUM_RECIPIENT_PREFIX),
            "{}",
            key.recipient
        );
    }
}

mod is_outdated {
    use super::*;

    #[test]
    fn reports_classic_key_outdated() {
        assert!(classic_key().is_outdated());
    }

    #[test]
    fn reports_current_key_not_outdated() {
        let current = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        assert!(!current.is_outdated());
    }
}

mod renew_schedule_key {
    use super::*;

    #[test]
    fn makes_classic_key_current() {
        let renewed = renew_schedule_key(&classic_key(), &passphrase(PASSPHRASE)).unwrap();

        assert!(!renewed.is_outdated());
    }

    #[tokio::test]
    async fn seals_bundles_same_passphrase_opens() {
        let renewed = renew_schedule_key(&classic_key(), &passphrase(PASSPHRASE)).unwrap();
        let source = Source::new().await;
        let bundle = source.write(&renewed).await;

        let staged = stage(&bundle, PASSPHRASE).await;

        assert!(staged.is_ok(), "{:?}", staged.err());
        source.provider.shutdown().await;
    }

    #[rstest]
    #[case::classic(classic_key())]
    #[case::current(create_schedule_key(&passphrase(PASSPHRASE)).unwrap())]
    fn refuses_wrong_passphrase(#[case] key: ScheduleKey) {
        let error = renew_schedule_key(&key, &passphrase(WRONG_PASSPHRASE)).unwrap_err();

        assert!(matches!(error, TransferError::WrongPassphrase), "{error:?}");
    }

    #[test]
    fn returns_current_key_unchanged() {
        let current = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();

        let renewed = renew_schedule_key(&current, &passphrase(PASSPHRASE)).unwrap();

        assert_eq!(renewed, current);
    }

    #[test]
    fn renews_classic_key_sealed_by_short_passphrase() {
        let weak = ScheduleKey::decode(WEAK_CLASSIC_KEY).unwrap();

        let renewed = renew_schedule_key(&weak, &passphrase(WEAK_PASSPHRASE)).unwrap();

        assert_eq!(
            (
                renewed.is_outdated(),
                renew_schedule_key(&renewed, &passphrase(WEAK_PASSPHRASE)).ok()
            ),
            (false, Some(renewed.clone()))
        );
    }

    #[rstest]
    #[case::malformed_secret(format!("{SECRET_KEY_PREFIX}PQ-1NOTAKEY").into_bytes())]
    #[case::not_utf8(vec![0xff, 0xfe, 0xfd])]
    fn reports_damaged_without_echoing_unreadable_secret(#[case] plaintext: Vec<u8>) {
        let key = ScheduleKey {
            recipient: classic_key().recipient,
            wrapped_identity: sealed_by_passphrase(&plaintext, PASSPHRASE),
        };

        let error = renew_schedule_key(&key, &passphrase(PASSPHRASE)).unwrap_err();

        assert!(
            matches!(error, TransferError::Damaged { .. })
                && !error.to_string().contains(SECRET_KEY_PREFIX),
            "{error}"
        );
    }
}

mod stage {
    use super::*;

    #[tokio::test]
    async fn reports_damaged_when_post_quantum_key_restores_classic_payload() {
        let dir = tempfile::tempdir().unwrap();
        let current = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let bundle = with_wrapped_identity(
            &classic_bundle(dir.path()),
            &current.wrapped_identity,
            dir.path(),
        );

        let error = super::stage(&bundle, PASSPHRASE).await.unwrap_err();

        assert!(matches!(error, TransferError::Damaged { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn reports_damaged_when_classic_key_restores_post_quantum_payload() {
        let dir = tempfile::tempdir().unwrap();
        let source = Source::new().await;
        let current = create_schedule_key(&passphrase(PASSPHRASE)).unwrap();
        let bundle = with_wrapped_identity(
            &source.write(&current).await,
            &classic_key().wrapped_identity,
            dir.path(),
        );

        let error = super::stage(&bundle, PASSPHRASE).await.unwrap_err();

        assert!(matches!(error, TransferError::Damaged { .. }), "{error:?}");
        source.provider.shutdown().await;
    }
}
