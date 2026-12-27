#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::{SQLITE_KEY, entry, files_under, sha256_hex};

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use age::secrecy::SecretString;
use forge_paths::{CREDENTIALS_KEY_FILE_NAME, LOGS_DIR_NAME, MEDIA_DIR_NAME, OVERLAYS_DIR_NAME};
use forge_storage::settings::core_settings::{
    BACKUP_SCHEDULE_CONTENT_FINGERPRINT, BACKUP_SCHEDULE_ENABLED, BACKUP_SCHEDULE_LAST_SUCCESS_AT,
};
use forge_storage::{
    CredentialId, CredentialsRepo, DATABASE_FILE_NAME, DataProvider, DatabaseFileSchema,
    EXPECTED_SCHEMA_VERSION, StorageError, StoredDatabase, StoredSchema,
};
use forge_storage_sqlite::{
    OpenConfig, SqliteBackend, SqliteCredentialsRepo, SqliteDatabaseFileSchema,
};
use forge_transfer::{
    BUNDLE_FORMAT_VERSION, BackupCategory, BackupDestination, BundleKind, BundleOrigin,
    BundleSummary, ContentEntry, ENCRYPTED_PAYLOAD_ENTRY_NAME, EncryptionScheme, FullBackupRequest,
    FullManifest, MANIFEST_ENTRY_NAME, MAX_DECRYPT_SCRYPT_WORK_FACTOR, Passphrase, PublicManifest,
    StageRequest, StagedRestore, TransferError, discard_staged_restore, read_bundle_summary,
    restore_staging_root, stage_full_restore, write_full_backup,
};
use rstest::rstest;
use tempfile::TempDir;
use time::OffsetDateTime;

const PASSPHRASE: &str = "correct horse battery staple";
const OTHER_PASSPHRASE: &str = "incorrect donkey battery clip";
const CHEAP_WORK_FACTOR: u8 = 2;
const DB_ENTRY: &str = "forge/forge.db";
const KEY_ENTRY: &str = "forge/credentials-key";
const MEDIA_ENTRY: &str = "forge/media/clip.ogg";
const DB_BYTES: &[u8] = b"database bytes";
const KEY_BYTES: &[u8] = b"thirty-two bytes of credential k";
const MEDIA_BYTES: &[u8] = b"media bytes";

type Expected = fn(&TransferError) -> bool;

struct FakeSchema(Option<StoredDatabase>);

impl DatabaseFileSchema for FakeSchema {
    fn applied_schema_version(&self, _: &Path) -> Result<Option<u32>, StorageError> {
        Ok(None)
    }

    fn inspect(&self, _: &Path) -> Result<Option<StoredDatabase>, StorageError> {
        Ok(self.0)
    }
}

fn schema_state(schema: StoredSchema, holds_credentials: bool) -> Arc<dyn DatabaseFileSchema> {
    Arc::new(FakeSchema(Some(StoredDatabase {
        schema,
        holds_credentials,
    })))
}

fn current_schema() -> Arc<dyn DatabaseFileSchema> {
    schema_state(
        StoredSchema::Current {
            version: EXPECTED_SCHEMA_VERSION,
        },
        false,
    )
}

fn add_file(builder: &mut tar::Builder<Vec<u8>>, path: &str, bytes: &[u8]) {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_size(bytes.len() as u64);
    header.set_mode(0o600);
    builder.append_data(&mut header, path, bytes).unwrap();
}

fn add_raw(
    builder: &mut tar::Builder<Vec<u8>>,
    name: &str,
    kind: tar::EntryType,
    link: &str,
    bytes: &[u8],
) {
    let mut header = tar::Header::new_gnu();
    header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
    header.as_gnu_mut().unwrap().linkname[..link.len()].copy_from_slice(link.as_bytes());
    header.set_entry_type(kind);
    header.set_size(bytes.len() as u64);
    header.set_mode(0o600);
    header.set_cksum();
    builder.append(&header, bytes).unwrap();
}

fn tar_gz(build: impl FnOnce(&mut tar::Builder<Vec<u8>>)) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    build(&mut builder);
    let tar = builder.into_inner().unwrap();
    common::gzip(&tar)
}

fn legacy(build: impl FnOnce(&mut tar::Builder<Vec<u8>>)) -> Vec<u8> {
    tar_gz(|b| {
        add_file(b, DB_ENTRY, DB_BYTES);
        build(b);
    })
}

fn encrypt(plaintext: &[u8], passphrase: &str) -> Vec<u8> {
    let mut recipient = age::scrypt::Recipient::new(SecretString::from(passphrase.to_owned()));
    recipient.set_work_factor(CHEAP_WORK_FACTOR);
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
            .unwrap();
    let mut writer = encryptor.wrap_output(Vec::new()).unwrap();
    writer.write_all(plaintext).unwrap();
    writer.finish().unwrap()
}

fn full_manifest(schema_version: u32, contents: Vec<ContentEntry>) -> Vec<u8> {
    full_manifest_in(schema_version, BackupCategory::all(), contents)
}

fn full_manifest_in(
    schema_version: u32,
    categories: Vec<BackupCategory>,
    contents: Vec<ContentEntry>,
) -> Vec<u8> {
    serde_json::to_vec(&FullManifest {
        format_version: BUNDLE_FORMAT_VERSION,
        kind: BundleKind::Full,
        forge_version: "0.0.0".to_owned(),
        schema_version,
        created_at: OffsetDateTime::UNIX_EPOCH,
        categories,
        contents,
    })
    .unwrap()
}

fn public_manifest() -> Vec<u8> {
    public_manifest_in(BackupCategory::all())
}

fn public_manifest_in(categories: Vec<BackupCategory>) -> Vec<u8> {
    serde_json::to_vec(&PublicManifest {
        format_version: BUNDLE_FORMAT_VERSION,
        kind: BundleKind::Full,
        encryption: EncryptionScheme::age_scrypt(),
        forge_version: "0.0.0".to_owned(),
        schema_version: EXPECTED_SCHEMA_VERSION,
        created_at: OffsetDateTime::UNIX_EPOCH,
        origin: BundleOrigin::Manual,
        categories,
        key_fingerprint: None,
        wrapped_identity: None,
    })
    .unwrap()
}

fn inner(manifest: &[u8], files: &[(&str, &[u8])]) -> Vec<u8> {
    tar_gz(|b| {
        add_file(b, MANIFEST_ENTRY_NAME, manifest);
        for (path, bytes) in files {
            add_file(b, path, bytes);
        }
    })
}

fn honest_inner(files: &[(&str, &[u8])]) -> Vec<u8> {
    let contents = files.iter().map(|(p, b)| entry(p, b)).collect();
    inner(&full_manifest(EXPECTED_SCHEMA_VERSION, contents), files)
}

fn outer(public: &[u8], payload: &[u8]) -> Vec<u8> {
    tar_gz(|b| {
        add_file(b, MANIFEST_ENTRY_NAME, public);
        add_file(b, ENCRYPTED_PAYLOAD_ENTRY_NAME, payload);
    })
}

fn sealed(files: &[(&str, &[u8])]) -> Vec<u8> {
    outer(
        &public_manifest(),
        &encrypt(&honest_inner(files), PASSPHRASE),
    )
}

struct Fixture {
    dir: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("data")).unwrap();
        Self { dir }
    }

    fn data_dir(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn bundle(&self) -> PathBuf {
        self.dir.path().join("input.forgebundle")
    }

    fn staging_leftovers(&self) -> usize {
        std::fs::read_dir(restore_staging_root(&self.data_dir()))
            .map(|entries| entries.count())
            .unwrap_or(0)
    }

    async fn stage(
        &self,
        bytes: &[u8],
        passphrase: Option<&str>,
        schema: Arc<dyn DatabaseFileSchema>,
    ) -> Result<StagedRestore, TransferError> {
        std::fs::write(self.bundle(), bytes).unwrap();
        stage_full_restore(StageRequest {
            bundle: self.bundle(),
            data_dir: self.data_dir(),
            passphrase: passphrase.map(|p| Passphrase::new(p.to_owned())),
            database_schema: schema,
        })
        .await
    }

    async fn refusal(&self, bytes: &[u8], passphrase: Option<&str>) -> TransferError {
        self.refusal_with(bytes, passphrase, current_schema()).await
    }

    async fn refusal_with(
        &self,
        bytes: &[u8],
        passphrase: Option<&str>,
        schema: Arc<dyn DatabaseFileSchema>,
    ) -> TransferError {
        let error = self.stage(bytes, passphrase, schema).await.unwrap_err();
        assert_eq!(
            self.staging_leftovers(),
            0,
            "staging must be removed after {error:?}"
        );
        error
    }

    async fn summary(&self, bytes: &[u8]) -> Result<BundleSummary, TransferError> {
        std::fs::write(self.bundle(), bytes).unwrap();
        read_bundle_summary(self.bundle()).await
    }
}

struct LiveData {
    dir: TempDir,
    provider: Arc<dyn DataProvider>,
}

impl LiveData {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let url = common::database_url(dir.path());
        let backend = common::open_backend(dir.path()).await;
        let pools = forge_storage_sqlite::connect_pools(&url).await.unwrap();
        SqliteCredentialsRepo::new(pools.clone(), SQLITE_KEY)
            .store(&CredentialId::new("twitch:broadcaster"), "token")
            .await
            .unwrap();
        pools.close().await;
        let data = dir.path();
        std::fs::write(data.join(CREDENTIALS_KEY_FILE_NAME), KEY_BYTES).unwrap();
        std::fs::create_dir_all(data.join(MEDIA_DIR_NAME).join("nested")).unwrap();
        std::fs::write(data.join(MEDIA_DIR_NAME).join("clip.ogg"), MEDIA_BYTES).unwrap();
        std::fs::write(
            data.join(MEDIA_DIR_NAME).join("nested").join("кліп.png"),
            b"unicode-named media",
        )
        .unwrap();
        std::fs::create_dir_all(data.join(OVERLAYS_DIR_NAME).join("alerts")).unwrap();
        std::fs::write(
            data.join(OVERLAYS_DIR_NAME)
                .join("alerts")
                .join("index.html"),
            b"<html></html>",
        )
        .unwrap();
        std::fs::create_dir_all(data.join(LOGS_DIR_NAME)).unwrap();
        std::fs::write(
            data.join(LOGS_DIR_NAME).join("forge.log"),
            b"not part of a backup",
        )
        .unwrap();
        Self {
            dir,
            provider: Arc::new(backend),
        }
    }

    fn data_dir(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }

    fn expected_payload(&self) -> BTreeMap<String, Vec<u8>> {
        let mut expected = files_under(self.dir.path());
        expected.retain(|path, _| {
            path == CREDENTIALS_KEY_FILE_NAME
                || path.starts_with(MEDIA_DIR_NAME)
                || path.starts_with(OVERLAYS_DIR_NAME)
        });
        expected
    }
}

async fn stage_real(bundle: PathBuf, data_dir: PathBuf, passphrase: Option<&str>) -> StagedRestore {
    stage_full_restore(StageRequest {
        bundle,
        data_dir,
        passphrase: passphrase.map(|p| Passphrase::new(p.to_owned())),
        database_schema: Arc::new(SqliteDatabaseFileSchema),
    })
    .await
    .unwrap()
}

fn staged_payload_without_database(staged: &StagedRestore) -> BTreeMap<String, Vec<u8>> {
    let mut staged_files = files_under(&staged.payload_dir());
    staged_files.remove(DATABASE_FILE_NAME);
    staged_files
}

fn flip_byte(bytes: &mut [u8], index: usize) {
    bytes[index] ^= 0x01;
}

fn tamper_header_mac(payload: &mut [u8]) {
    let marker = b"\n--- ";
    let at = payload
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap()
        + marker.len();
    payload[at] = if payload[at] == b'A' { b'B' } else { b'A' };
}

fn with_work_factor(payload: &[u8], log_n: u8) -> Vec<u8> {
    let stanza = b"-> scrypt ";
    let start = payload
        .windows(stanza.len())
        .position(|w| w == stanza)
        .unwrap();
    let line_end = start + payload[start..].iter().position(|&b| b == b'\n').unwrap();
    let factor_start = start
        + payload[start..line_end]
            .iter()
            .rposition(|&b| b == b' ')
            .unwrap()
        + 1;
    let mut rewritten = payload[..factor_start].to_vec();
    rewritten.extend_from_slice(log_n.to_string().as_bytes());
    rewritten.extend_from_slice(&payload[line_end..]);
    rewritten
}

fn manifest_json(
    kind: &str,
    format: u32,
    schema: u32,
    scheme: &str,
    scheme_version: u32,
) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "format_version": format,
        "kind": kind,
        "encryption": { "id": scheme, "version": scheme_version },
        "forge_version": "9.9.9",
        "schema_version": schema,
        "created_at": "2030-01-01T00:00:00Z",
    }))
    .unwrap()
}

fn manifest_only(manifest: &[u8]) -> Vec<u8> {
    tar_gz(|b| add_file(b, MANIFEST_ENTRY_NAME, manifest))
}

fn previous_writer_layout(data_dir: &Path) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    builder.follow_symlinks(false);
    let root = Path::new("forge");
    builder
        .append_path_with_name(data_dir.join("snapshot.db"), root.join(DATABASE_FILE_NAME))
        .unwrap();
    builder
        .append_path_with_name(
            data_dir.join(CREDENTIALS_KEY_FILE_NAME),
            root.join(CREDENTIALS_KEY_FILE_NAME),
        )
        .unwrap();
    builder
        .append_dir_all(root.join(MEDIA_DIR_NAME), data_dir.join(MEDIA_DIR_NAME))
        .unwrap();
    let tar = builder.into_inner().unwrap();
    common::gzip(&tar)
}

fn sealed_with_labels(
    public: Vec<BackupCategory>,
    inner_categories: Vec<BackupCategory>,
    files: &[(&str, &[u8])],
) -> Vec<u8> {
    let contents = files.iter().map(|(p, b)| entry(p, b)).collect();
    let manifest = full_manifest_in(EXPECTED_SCHEMA_VERSION, inner_categories, contents);
    outer(
        &public_manifest_in(public),
        &encrypt(&inner(&manifest, files), PASSPHRASE),
    )
}

fn manifest_without_categories(contents: &[ContentEntry]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "format_version": BUNDLE_FORMAT_VERSION,
        "kind": "full",
        "forge_version": "0.6.0",
        "schema_version": EXPECTED_SCHEMA_VERSION,
        "created_at": "2026-10-01T00:00:00Z",
        "contents": contents,
    }))
    .unwrap()
}

async fn write_live_backup(live: &LiveData) -> PathBuf {
    let bundle = write_full_backup(FullBackupRequest {
        provider: live.provider.clone(),
        data_dir: live.data_dir(),
        destination: BackupDestination::BackupsDir,
        passphrase: Passphrase::new(PASSPHRASE.to_owned()),
    })
    .await
    .unwrap();
    live.provider.shutdown().await;
    bundle
}

fn current_version_probe() -> Arc<dyn DatabaseFileSchema> {
    schema_state(
        StoredSchema::Current {
            version: EXPECTED_SCHEMA_VERSION,
        },
        true,
    )
}

fn honest_payload() -> Vec<u8> {
    encrypt(
        &honest_inner(&[(DB_ENTRY, DB_BYTES), (MEDIA_ENTRY, &[7_u8; 4096])]),
        PASSPHRASE,
    )
}

fn flipped_payload_byte(payload: Vec<u8>) -> Vec<u8> {
    let mut flipped = payload.clone();
    flip_byte(&mut flipped, payload.len() - 20);
    outer(&public_manifest(), &flipped)
}

fn truncated_payload(payload: Vec<u8>) -> Vec<u8> {
    outer(&public_manifest(), &payload[..payload.len() - 20])
}

fn truncated_file(payload: Vec<u8>) -> Vec<u8> {
    let whole = outer(&public_manifest(), &payload);
    whole[..whole.len() * 3 / 4].to_vec()
}

fn tampered_header_mac(payload: Vec<u8>) -> Vec<u8> {
    let mut tampered = payload;
    tamper_header_mac(&mut tampered);
    outer(&public_manifest(), &tampered)
}

mod write_full_backup {
    use super::*;

    #[tokio::test]
    async fn fails_without_partial_file_when_destination_occupied() {
        let live = LiveData::new().await;
        let folder = TempDir::new().unwrap();
        let occupied = folder.path().join("taken.forgebackup");
        std::fs::create_dir(&occupied).unwrap();
        std::fs::write(occupied.join("kept"), b"kept").unwrap();

        let result = write_full_backup(FullBackupRequest {
            provider: live.provider.clone(),
            data_dir: live.data_dir(),
            destination: BackupDestination::File(occupied.clone()),
            passphrase: Passphrase::new(PASSPHRASE.to_owned()),
        })
        .await;
        live.provider.shutdown().await;

        assert!(matches!(result, Err(TransferError::Io(_))), "{result:?}");
        assert_eq!(
            files_under(folder.path()).keys().collect::<Vec<_>>(),
            [&"taken.forgebackup/kept".to_owned()],
        );
    }

    #[tokio::test]
    async fn refuses_short_passphrase_before_writing() {
        let live = LiveData::new().await;
        let destination = live.dir.path().join("out.forgebundle");

        let result = write_full_backup(FullBackupRequest {
            provider: live.provider.clone(),
            data_dir: live.data_dir(),
            destination: BackupDestination::File(destination.clone()),
            passphrase: Passphrase::new("eleven char".to_owned()),
        })
        .await;
        live.provider.shutdown().await;

        assert!(matches!(
            result,
            Err(TransferError::PassphraseTooShort { .. })
        ));
        assert!(!destination.exists());
    }

    #[tokio::test]
    async fn leaves_only_bundle_in_backups_dir() {
        let live = LiveData::new().await;

        let bundle = write_live_backup(&live).await;

        assert_eq!(
            files_under(bundle.parent().unwrap())
                .keys()
                .collect::<Vec<_>>(),
            [&bundle.file_name().unwrap().to_string_lossy().into_owned()],
        );
    }
}

mod round_trip {
    use super::*;

    #[tokio::test]
    async fn summary_reports_full_current_schema() {
        let live = LiveData::new().await;
        let bundle = write_live_backup(&live).await;

        let summary = read_bundle_summary(bundle).await.unwrap();

        assert!(matches!(
            &summary,
            BundleSummary::Encrypted(m) if m.kind == BundleKind::Full && m.schema_version == EXPECTED_SCHEMA_VERSION
        ));
    }

    #[tokio::test]
    async fn stages_backup_scope_byte_for_byte() {
        let live = LiveData::new().await;
        let bundle = write_live_backup(&live).await;

        let staged = stage_real(bundle, live.data_dir(), Some(PASSPHRASE)).await;

        assert_eq!(
            staged_payload_without_database(&staged),
            live.expected_payload()
        );
    }

    #[tokio::test]
    async fn staged_database_holds_credentials() {
        let live = LiveData::new().await;
        let bundle = write_live_backup(&live).await;
        let staged = stage_real(bundle, live.data_dir(), Some(PASSPHRASE)).await;

        let database = staged.database_file();
        let inspected =
            tokio::task::spawn_blocking(move || SqliteDatabaseFileSchema.inspect(&database))
                .await
                .unwrap()
                .unwrap();

        assert_eq!(
            inspected,
            Some(StoredDatabase {
                schema: StoredSchema::Current {
                    version: EXPECTED_SCHEMA_VERSION
                },
                holds_credentials: true,
            })
        );
    }

    #[tokio::test]
    async fn restores_settings_without_schedule_progress() {
        let live = LiveData::new().await;
        let repo = live.provider.settings_repo();
        forge_storage::write_setting(
            repo.as_ref(),
            &BACKUP_SCHEDULE_LAST_SUCCESS_AT,
            &Some("2026-10-21T12:00:00Z".to_owned()),
        )
        .await
        .unwrap();
        forge_storage::write_setting(
            repo.as_ref(),
            &BACKUP_SCHEDULE_CONTENT_FINGERPRINT,
            &Some("abc123".to_owned()),
        )
        .await
        .unwrap();
        forge_storage::write_setting(repo.as_ref(), &BACKUP_SCHEDULE_ENABLED, &true)
            .await
            .unwrap();
        let bundle = write_live_backup(&live).await;

        let staged = stage_real(bundle, live.data_dir(), Some(PASSPHRASE)).await;

        let reopened = tempfile::tempdir().unwrap();
        let copy = reopened.path().join(DATABASE_FILE_NAME);
        std::fs::copy(staged.database_file(), &copy).unwrap();
        let restored = SqliteBackend::open(OpenConfig::fixed_key(
            &format!("sqlite://{}", copy.display()),
            SQLITE_KEY,
            reopened.path().join(MEDIA_DIR_NAME),
        ))
        .await
        .unwrap();
        let stored = restored.stored_setting_rows().await.unwrap();
        restored.shutdown().await;
        let found: Vec<Option<String>> = [
            BACKUP_SCHEDULE_LAST_SUCCESS_AT.name(),
            BACKUP_SCHEDULE_CONTENT_FINGERPRINT.name(),
            BACKUP_SCHEDULE_ENABLED.name(),
        ]
        .map(|key| {
            stored
                .iter()
                .find(|row| row.key == key)
                .map(|row| row.value.clone())
        })
        .into();
        assert_eq!(found, [None, None, Some("true".to_owned())]);
    }
}

mod passphrase {
    use super::*;

    #[test]
    fn debug_hides_secret() {
        let shown = format!("{:?}", Passphrase::new(PASSPHRASE.to_owned()));

        assert!(!shown.contains("horse"));
    }
}

mod stage {
    use super::*;

    #[tokio::test]
    async fn reports_wrong_passphrase_for_other_passphrase() {
        let fx = Fixture::new();
        let bundle = sealed(&[(DB_ENTRY, DB_BYTES)]);

        let error = fx.refusal(&bundle, Some(OTHER_PASSPHRASE)).await;

        assert!(matches!(error, TransferError::WrongPassphrase));
    }

    #[rstest]
    #[case::flipped_payload_byte(flipped_payload_byte)]
    #[case::truncated_payload(truncated_payload)]
    #[case::truncated_file(truncated_file)]
    #[case::tampered_header_mac(tampered_header_mac)]
    #[tokio::test]
    async fn reports_damaged_not_wrong_passphrase(#[case] damage: fn(Vec<u8>) -> Vec<u8>) {
        let fx = Fixture::new();

        let error = fx
            .refusal(&damage(honest_payload()), Some(PASSPHRASE))
            .await;

        assert!(matches!(error, TransferError::Damaged { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn refuses_work_factor_above_cap() {
        let fx = Fixture::new();
        let payload = encrypt(&honest_inner(&[(DB_ENTRY, DB_BYTES)]), PASSPHRASE);
        let hostile = with_work_factor(&payload, MAX_DECRYPT_SCRYPT_WORK_FACTOR + 1);

        let error = fx
            .refusal(&outer(&public_manifest(), &hostile), Some(PASSPHRASE))
            .await;

        assert!(matches!(
            error,
            TransferError::ExcessiveWorkFactor { required, cap }
                if required == MAX_DECRYPT_SCRYPT_WORK_FACTOR + 1 && cap == MAX_DECRYPT_SCRYPT_WORK_FACTOR
        ));
    }

    #[tokio::test]
    async fn reports_damaged_when_payload_sealed_to_key() {
        let fx = Fixture::new();
        let identity = age::pq::Identity::generate();
        let recipient = identity.to_public();
        let encryptor =
            age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
                .unwrap();
        let mut writer = encryptor.wrap_output(Vec::new()).unwrap();
        writer
            .write_all(&honest_inner(&[(DB_ENTRY, DB_BYTES)]))
            .unwrap();
        let payload = writer.finish().unwrap();

        let error = fx
            .refusal(&outer(&public_manifest(), &payload), Some(PASSPHRASE))
            .await;

        assert!(matches!(error, TransferError::Damaged { .. }));
    }

    #[tokio::test]
    async fn refuses_newer_format_before_asking_passphrase() {
        let fx = Fixture::new();
        let manifest = manifest_json(
            "full",
            BUNDLE_FORMAT_VERSION + 1,
            EXPECTED_SCHEMA_VERSION,
            EncryptionScheme::AGE_SCRYPT_ID,
            EncryptionScheme::AGE_SCRYPT_VERSION,
        );

        let error = fx.refusal(&manifest_only(&manifest), None).await;

        assert!(matches!(error, TransferError::NewerFormat { .. }));
    }

    #[tokio::test]
    async fn requires_passphrase_for_encrypted_bundle() {
        let fx = Fixture::new();

        let error = fx.refusal(&sealed(&[(DB_ENTRY, DB_BYTES)]), None).await;

        assert!(matches!(error, TransferError::PassphraseRequired));
    }

    #[tokio::test]
    async fn refuses_newer_inner_schema_despite_current_public_manifest() {
        let fx = Fixture::new();
        let files: [(&str, &[u8]); 1] = [(DB_ENTRY, DB_BYTES)];
        let manifest = full_manifest(
            EXPECTED_SCHEMA_VERSION + 1,
            files.iter().map(|(p, b)| entry(p, b)).collect(),
        );
        let bundle = outer(
            &public_manifest(),
            &encrypt(&inner(&manifest, &files), PASSPHRASE),
        );

        let error = fx.refusal(&bundle, Some(PASSPHRASE)).await;

        assert!(matches!(error, TransferError::NewerSchema { .. }));
    }

    #[rstest]
    #[case::parent_climb("forge/media/../../escape", tar::EntryType::Regular, "")]
    #[case::absolute_path("/forge/media/clip.ogg", tar::EntryType::Regular, "")]
    #[case::symlink("forge/media/link", tar::EntryType::Symlink, "/etc/passwd")]
    #[case::hardlink("forge/media/hard", tar::EntryType::Link, DB_ENTRY)]
    #[case::outside_forge_folder("other/clip.ogg", tar::EntryType::Regular, "")]
    #[case::unlisted_top_level("forge/notes.txt", tar::EntryType::Regular, "")]
    #[case::excluded_folder("forge/logs/forge.log", tar::EntryType::Regular, "")]
    #[case::reserved_character("forge/media/a:b.ogg", tar::EntryType::Regular, "")]
    #[tokio::test]
    async fn refuses_unsafe_entry(
        #[case] name: &str,
        #[case] kind: tar::EntryType,
        #[case] link: &str,
    ) {
        let fx = Fixture::new();
        let bytes = legacy(|b| add_raw(b, name, kind, link, b"x"));

        let error = fx.refusal(&bytes, None).await;

        assert!(
            matches!(error, TransferError::UnsafeEntry { .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn refuses_duplicate_entry() {
        let fx = Fixture::new();
        let bytes = legacy(|b| {
            add_file(b, MEDIA_ENTRY, MEDIA_BYTES);
            add_file(b, MEDIA_ENTRY, b"replacement");
        });

        let error = fx.refusal(&bytes, None).await;

        assert!(matches!(error, TransferError::UnsafeEntry { path, .. } if path == MEDIA_ENTRY));
    }

    fn wrong_size() -> ContentEntry {
        let mut entry = entry(MEDIA_ENTRY, MEDIA_BYTES);
        entry.size += 1;
        entry
    }

    fn wrong_digest() -> ContentEntry {
        let mut entry = entry(MEDIA_ENTRY, MEDIA_BYTES);
        entry.sha256_hex = sha256_hex(b"other bytes");
        entry
    }

    fn is_digest_mismatch_of_media(error: &TransferError) -> bool {
        matches!(error, TransferError::DigestMismatch { path } if path == MEDIA_ENTRY)
    }

    fn is_contents_mismatch_of_media(error: &TransferError) -> bool {
        matches!(error, TransferError::ContentsMismatch { path } if path == MEDIA_ENTRY)
    }

    #[rstest]
    #[case::size_mismatch(vec![entry(DB_ENTRY, DB_BYTES), wrong_size()], 2, is_digest_mismatch_of_media)]
    #[case::digest_mismatch(vec![entry(DB_ENTRY, DB_BYTES), wrong_digest()], 2, is_digest_mismatch_of_media)]
    #[case::unlisted_entry(vec![entry(DB_ENTRY, DB_BYTES)], 2, is_contents_mismatch_of_media)]
    #[case::missing_entry(
        vec![entry(DB_ENTRY, DB_BYTES), entry(MEDIA_ENTRY, MEDIA_BYTES)],
        1,
        is_contents_mismatch_of_media
    )]
    #[tokio::test]
    async fn refuses_manifest_disagreement(
        #[case] contents: Vec<ContentEntry>,
        #[case] archived_count: usize,
        #[case] expected: Expected,
    ) {
        let fx = Fixture::new();
        let files: [(&str, &[u8]); 2] = [(DB_ENTRY, DB_BYTES), (MEDIA_ENTRY, MEDIA_BYTES)];
        let manifest = full_manifest(EXPECTED_SCHEMA_VERSION, contents);
        let bundle = outer(
            &public_manifest(),
            &encrypt(&inner(&manifest, &files[..archived_count]), PASSPHRASE),
        );

        let error = fx.refusal(&bundle, Some(PASSPHRASE)).await;

        assert!(expected(&error), "{error:?}");
    }

    #[tokio::test]
    async fn reports_damaged_when_data_follows_payload() {
        let fx = Fixture::new();
        let payload = encrypt(&honest_inner(&[(DB_ENTRY, DB_BYTES)]), PASSPHRASE);
        let bundle = tar_gz(|b| {
            add_file(b, MANIFEST_ENTRY_NAME, &public_manifest());
            add_file(b, ENCRYPTED_PAYLOAD_ENTRY_NAME, &payload);
            add_file(b, "smuggled.bin", b"extra");
        });

        let error = fx.refusal(&bundle, Some(PASSPHRASE)).await;

        assert!(matches!(error, TransferError::Damaged { .. }));
    }

    #[tokio::test]
    async fn stages_manifestless_previous_layout_as_legacy() {
        let fx = Fixture::new();
        let source = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("snapshot.db"), DB_BYTES).unwrap();
        std::fs::write(source.path().join(CREDENTIALS_KEY_FILE_NAME), KEY_BYTES).unwrap();
        std::fs::create_dir_all(source.path().join(MEDIA_DIR_NAME).join("sub")).unwrap();
        std::fs::write(
            source
                .path()
                .join(MEDIA_DIR_NAME)
                .join("sub")
                .join("clip.ogg"),
            MEDIA_BYTES,
        )
        .unwrap();

        let staged = fx
            .stage(
                &previous_writer_layout(source.path()),
                None,
                current_version_probe(),
            )
            .await
            .unwrap();

        assert_eq!(
            files_under(&staged.payload_dir()),
            BTreeMap::from([
                (DATABASE_FILE_NAME.to_owned(), DB_BYTES.to_vec()),
                (CREDENTIALS_KEY_FILE_NAME.to_owned(), KEY_BYTES.to_vec()),
                (
                    format!("{MEDIA_DIR_NAME}/sub/clip.ogg"),
                    MEDIA_BYTES.to_vec(),
                ),
            ])
        );
    }

    #[rstest]
    #[case::empty_file(Vec::new())]
    #[case::not_gzip(b"PK\x03\x04 zip bytes".to_vec())]
    #[case::gzip_of_non_tar(common::gzip(b"plain text, not a tar"))]
    #[case::empty_tar_gz(tar_gz(|_| {}))]
    #[case::other_first_entry(tar_gz(|b| add_file(b, "README.md", b"hello")))]
    #[case::database_not_first(tar_gz(|b| {
        add_file(b, MEDIA_ENTRY, MEDIA_BYTES);
        add_file(b, DB_ENTRY, DB_BYTES);
    }))]
    #[tokio::test]
    async fn refuses_not_a_bundle(#[case] bytes: Vec<u8>) {
        let fx = Fixture::new();

        let error = fx.refusal(&bytes, None).await;

        assert!(matches!(error, TransferError::NotABundle), "{error:?}");
    }

    #[rstest]
    #[case::newer_schema(
        Some(StoredSchema::Current { version: EXPECTED_SCHEMA_VERSION + 1 }),
        |e: &TransferError| matches!(e, TransferError::NewerSchema { .. })
    )]
    #[case::pre_baseline(
        Some(StoredSchema::PreBaseline { found: 44 }),
        |e: &TransferError| matches!(e, TransferError::SchemaNotAdoptable { found: 44, .. })
    )]
    #[case::unrecognized(
        Some(StoredSchema::Unrecognized),
        |e: &TransferError| matches!(e, TransferError::UnrecognizedDatabase)
    )]
    #[case::no_database(None, |e: &TransferError| matches!(e, TransferError::MissingDatabase))]
    #[tokio::test]
    async fn refuses_archived_database_state(
        #[case] schema: Option<StoredSchema>,
        #[case] expected: Expected,
    ) {
        let fx = Fixture::new();
        let probe: Arc<dyn DatabaseFileSchema> =
            Arc::new(FakeSchema(schema.map(|schema| StoredDatabase {
                schema,
                holds_credentials: false,
            })));

        let error = fx.refusal_with(&legacy(|_| {}), None, probe).await;

        assert!(expected(&error), "{error:?}");
    }

    #[tokio::test]
    async fn refuses_database_with_logins_but_no_key() {
        let fx = Fixture::new();

        let error = fx
            .refusal_with(&legacy(|_| {}), None, current_version_probe())
            .await;

        assert!(matches!(error, TransferError::MissingCredentialsKey));
    }

    #[tokio::test]
    async fn stages_database_without_logins_keyless() {
        let fx = Fixture::new();

        let staged = fx
            .stage(&legacy(|_| {}), None, current_schema())
            .await
            .unwrap();

        assert_eq!(staged.credentials_key_file(), None);
    }

    #[tokio::test]
    async fn stages_bundled_credentials_key() {
        let fx = Fixture::new();

        let staged = fx
            .stage(
                &sealed(&[(DB_ENTRY, DB_BYTES), (KEY_ENTRY, KEY_BYTES)]),
                Some(PASSPHRASE),
                current_version_probe(),
            )
            .await
            .unwrap();

        assert_eq!(
            std::fs::read(staged.credentials_key_file().unwrap()).unwrap(),
            KEY_BYTES
        );
    }

    #[rstest]
    #[case::public_narrower(
        vec![BackupCategory::Database],
        vec![BackupCategory::Database, BackupCategory::Media]
    )]
    #[case::public_wider(
        vec![BackupCategory::Database, BackupCategory::Media],
        vec![BackupCategory::Database]
    )]
    #[tokio::test]
    async fn reports_damaged_on_category_label_mismatch(
        #[case] public: Vec<BackupCategory>,
        #[case] inner_categories: Vec<BackupCategory>,
    ) {
        let fx = Fixture::new();
        let bundle = sealed_with_labels(public, inner_categories, &[(DB_ENTRY, DB_BYTES)]);

        let error = fx.refusal(&bundle, Some(PASSPHRASE)).await;

        assert!(matches!(error, TransferError::Damaged { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn refuses_content_outside_listed_categories() {
        let fx = Fixture::new();
        let database_only = vec![BackupCategory::Database];
        let files: [(&str, &[u8]); 2] = [(DB_ENTRY, DB_BYTES), (MEDIA_ENTRY, MEDIA_BYTES)];

        let error = fx
            .refusal(
                &sealed_with_labels(database_only.clone(), database_only, &files),
                Some(PASSPHRASE),
            )
            .await;

        assert!(matches!(error, TransferError::ContentsMismatch { path } if path == MEDIA_ENTRY));
    }

    #[rstest]
    #[case::public_label(vec![BackupCategory::Media], BackupCategory::all())]
    #[case::inner_label(BackupCategory::all(), vec![BackupCategory::Media])]
    #[tokio::test]
    async fn reports_damaged_when_label_omits_database(
        #[case] public: Vec<BackupCategory>,
        #[case] inner_categories: Vec<BackupCategory>,
    ) {
        let fx = Fixture::new();
        let bundle = sealed_with_labels(public, inner_categories, &[(DB_ENTRY, DB_BYTES)]);

        let error = fx.refusal(&bundle, Some(PASSPHRASE)).await;

        assert!(matches!(error, TransferError::Damaged { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn restores_every_folder_from_pre_category_bundle() {
        let fx = Fixture::new();
        let overlay_entry = "forge/overlays/alerts/index.html";
        let files: [(&str, &[u8]); 3] = [
            (DB_ENTRY, DB_BYTES),
            (MEDIA_ENTRY, MEDIA_BYTES),
            (overlay_entry, b"<html></html>"),
        ];
        let contents: Vec<ContentEntry> = files.iter().map(|(p, b)| entry(p, b)).collect();
        let public = manifest_json(
            "full",
            BUNDLE_FORMAT_VERSION,
            EXPECTED_SCHEMA_VERSION,
            EncryptionScheme::AGE_SCRYPT_ID,
            EncryptionScheme::AGE_SCRYPT_VERSION,
        );
        let payload = encrypt(
            &inner(&manifest_without_categories(&contents), &files),
            PASSPHRASE,
        );

        let staged = fx
            .stage(
                &outer(&public, &payload),
                Some(PASSPHRASE),
                current_schema(),
            )
            .await
            .unwrap();

        let expected: BTreeMap<String, Vec<u8>> = files
            .iter()
            .map(|(path, bytes)| {
                let relative = path.split('/').skip(1).collect::<Vec<_>>().join("/");
                (relative, bytes.to_vec())
            })
            .collect();
        assert_eq!(files_under(&staged.payload_dir()), expected);
    }
}

mod read_bundle_summary {
    use super::*;

    const NEWER_FORMAT: u32 = BUNDLE_FORMAT_VERSION + 1;
    const NEWER_SCHEMA: u32 = EXPECTED_SCHEMA_VERSION + 1;

    #[rstest]
    #[case::format_over_unknown_kind(
        manifest_json("not-a-kind", NEWER_FORMAT, NEWER_SCHEMA, "argon2", 1),
        |e: &TransferError| matches!(e, TransferError::NewerFormat { found, .. } if *found == NEWER_FORMAT)
    )]
    #[case::kind_over_schema_and_scheme(
        manifest_json("not-a-kind", BUNDLE_FORMAT_VERSION, NEWER_SCHEMA, "argon2", 1),
        |e: &TransferError| matches!(e, TransferError::UnknownKind { kind } if kind == "not-a-kind")
    )]
    #[case::format_over_schema_and_scheme(
        manifest_json("full", NEWER_FORMAT, NEWER_SCHEMA, "argon2", 1),
        |e: &TransferError| matches!(e, TransferError::NewerFormat { found, .. } if *found == NEWER_FORMAT)
    )]
    #[case::schema_over_scheme(
        manifest_json("full", BUNDLE_FORMAT_VERSION, NEWER_SCHEMA, "argon2", 1),
        |e: &TransferError| matches!(e, TransferError::NewerSchema { found, .. } if *found == NEWER_SCHEMA)
    )]
    #[case::unknown_scheme_id(
        manifest_json("full", BUNDLE_FORMAT_VERSION, EXPECTED_SCHEMA_VERSION, "argon2", 1),
        |e: &TransferError| matches!(e, TransferError::UnknownEncryption { scheme, .. } if scheme == "argon2")
    )]
    #[case::unknown_scheme_version(
        manifest_json(
            "full",
            BUNDLE_FORMAT_VERSION,
            EXPECTED_SCHEMA_VERSION,
            EncryptionScheme::AGE_SCRYPT_ID,
            EncryptionScheme::AGE_SCRYPT_VERSION + 1,
        ),
        |e: &TransferError| matches!(
            e,
            TransferError::UnknownEncryption { version, .. }
                if *version == EncryptionScheme::AGE_SCRYPT_VERSION + 1
        )
    )]
    #[tokio::test]
    async fn refusal_precedence(#[case] manifest: Vec<u8>, #[case] expected: Expected) {
        let fx = Fixture::new();

        let error = fx.summary(&manifest_only(&manifest)).await.unwrap_err();

        assert!(expected(&error), "{error:?}");
    }

    #[tokio::test]
    async fn reads_legacy_without_passphrase() {
        let fx = Fixture::new();

        let summary = fx.summary(&legacy(|_| {})).await.unwrap();

        assert_eq!(summary, BundleSummary::LegacyUnencrypted);
    }

    #[tokio::test]
    async fn reports_damaged_when_wrapped_scheme_lacks_key() {
        let fx = Fixture::new();
        let manifest = manifest_json(
            "full",
            BUNDLE_FORMAT_VERSION,
            EXPECTED_SCHEMA_VERSION,
            EncryptionScheme::AGE_X25519_WRAPPED_ID,
            EncryptionScheme::AGE_X25519_WRAPPED_VERSION,
        );

        let error = fx.summary(&manifest_only(&manifest)).await.unwrap_err();

        assert!(matches!(error, TransferError::Damaged { .. }));
    }

    #[tokio::test]
    async fn reads_pre_category_bundle_as_manual_full_backup() {
        let fx = Fixture::new();
        let manifest = manifest_json(
            "full",
            BUNDLE_FORMAT_VERSION,
            EXPECTED_SCHEMA_VERSION,
            EncryptionScheme::AGE_SCRYPT_ID,
            EncryptionScheme::AGE_SCRYPT_VERSION,
        );

        let summary = fx.summary(&manifest_only(&manifest)).await.unwrap();

        assert!(matches!(
            &summary,
            BundleSummary::Encrypted(m)
                if m.categories == BackupCategory::all()
                    && m.origin == BundleOrigin::Manual
                    && m.wrapped_identity.is_none()
        ));
    }
}

mod discard_staged_restore {
    use super::*;

    #[tokio::test]
    async fn removes_staging_files() {
        let fx = Fixture::new();
        let staged = fx
            .stage(&legacy(|_| {}), None, current_schema())
            .await
            .unwrap();
        let staging_dir = staged.staging_dir().to_path_buf();

        discard_staged_restore(staged).await.unwrap();

        assert!(!staging_dir.exists());
    }
}
