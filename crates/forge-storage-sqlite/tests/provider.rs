#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::DataProvider;
use forge_types::Variant;

use crate::common;
use common::TEST_KEY;

fn sibling(path: &std::path::Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.file_name().expect("a file name").to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

mod export {
    use super::*;

    struct WalExport {
        export_dir: tempfile::TempDir,
        export_path: std::path::PathBuf,
        _source_dir: tempfile::TempDir,
    }

    async fn export_with_write_in_wal() -> WalExport {
        let source_dir = tempfile::tempdir().expect("a temporary database directory");
        let source_path = source_dir.path().join(forge_storage::DATABASE_FILE_NAME);
        let export_dir = tempfile::tempdir().expect("a temporary export directory");
        let export_path = export_dir.path().join("export.db");
        let backend =
            common::sandboxed_backend_at(&common::sqlite_url(&source_path), TEST_KEY).await;
        backend
            .globals_repo()
            .set("exported", Variant::Int(7), true)
            .await
            .expect("set must succeed");
        let wal_len = std::fs::metadata(sibling(&source_path, "-wal"))
            .expect("the source WAL exists")
            .len();
        assert!(
            wal_len > 0,
            "the write must still sit in the WAL before export"
        );

        backend
            .export(&export_path)
            .await
            .expect("export must succeed");
        backend.shutdown().await;
        WalExport {
            export_dir,
            export_path,
            _source_dir: source_dir,
        }
    }

    async fn export_over_existing_file() -> (
        Result<(), forge_storage::StorageError>,
        std::path::PathBuf,
        tempfile::TempDir,
    ) {
        let dir = tempfile::tempdir().expect("a temporary database directory");
        let source_path = dir.path().join(forge_storage::DATABASE_FILE_NAME);
        let export_path = dir.path().join("existing.db");
        std::fs::write(&export_path, EXISTING_BYTES).expect("seed the existing file");
        let backend =
            common::sandboxed_backend_at(&common::sqlite_url(&source_path), TEST_KEY).await;

        let result = backend.export(&export_path).await;

        (result, export_path, dir)
    }

    const EXISTING_BYTES: &[u8] = b"an unrelated file the user already had";

    #[tokio::test]
    async fn writes_single_file() {
        let export = export_with_write_in_wal().await;

        let exported_files: Vec<_> = std::fs::read_dir(export.export_dir.path())
            .expect("the export directory is readable")
            .map(|entry| entry.expect("a directory entry").file_name())
            .collect();

        assert_eq!(exported_files, vec![std::ffi::OsString::from("export.db")]);
    }

    #[tokio::test]
    async fn includes_writes_still_in_wal() {
        let export = export_with_write_in_wal().await;

        let reopened =
            common::sandboxed_backend_at(&common::sqlite_url(&export.export_path), TEST_KEY).await;
        let got = reopened
            .globals_repo()
            .get("exported")
            .await
            .expect("get must succeed");

        assert_eq!(got, Some(Variant::Int(7)));
    }

    #[tokio::test]
    async fn refuses_existing_target() {
        let (result, _export_path, _dir) = export_over_existing_file().await;

        assert!(
            matches!(
                &result,
                Err(forge_storage::StorageError::Io(error))
                    if error.kind() == std::io::ErrorKind::AlreadyExists
            ),
            "got {result:?}"
        );
    }

    #[tokio::test]
    async fn keeps_existing_target_bytes() {
        let (_result, export_path, _dir) = export_over_existing_file().await;

        assert_eq!(
            std::fs::read(&export_path).expect("the existing file is readable"),
            EXISTING_BYTES
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn creates_owner_only_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("a temporary database directory");
        let source_path = dir.path().join(forge_storage::DATABASE_FILE_NAME);
        let export_dir = tempfile::tempdir().expect("a temporary export directory");
        let export_path = export_dir.path().join("export.db");
        let backend =
            common::sandboxed_backend_at(&common::sqlite_url(&source_path), TEST_KEY).await;

        backend
            .export(&export_path)
            .await
            .expect("export must succeed");

        let mode = std::fs::metadata(&export_path)
            .expect("the export exists")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[tokio::test]
async fn schema_version_matches_expected_after_migration() {
    let backend = common::migrated_backend(TEST_KEY).await;

    let version = backend
        .schema_version()
        .await
        .expect("schema version must be readable");

    assert_eq!(version, forge_storage::EXPECTED_SCHEMA_VERSION);
}

#[tokio::test]
async fn database_unit_file_names_match_files_on_disk() {
    let dir = tempfile::tempdir().expect("a temporary database directory");
    let db_path = dir.path().join(forge_storage::DATABASE_FILE_NAME);
    let backend = common::sandboxed_backend_at(&common::sqlite_url(&db_path), TEST_KEY).await;
    backend
        .globals_repo()
        .set("touch", Variant::Bool(true), false)
        .await
        .expect("set must succeed");

    let mut on_disk: Vec<String> = std::fs::read_dir(dir.path())
        .expect("the database directory is readable")
        .map(|entry| {
            entry
                .expect("a directory entry")
                .file_name()
                .into_string()
                .expect("utf-8 file name")
        })
        .collect();
    on_disk.sort();
    let mut expected = forge_storage::database_unit_file_names().to_vec();
    expected.sort();

    assert_eq!(on_disk, expected);
}

#[tokio::test]
async fn queries_fail_after_shutdown() {
    let backend = common::migrated_backend(TEST_KEY).await;
    forge_storage::write_setting(
        backend.settings_repo().as_ref(),
        &forge_storage::settings::core_settings::THEME,
        &Some("catppuccin_mocha".to_owned()),
    )
    .await
    .expect("write before shutdown succeeds");

    backend.shutdown().await;

    let result = forge_storage::read_setting(
        backend.settings_repo().as_ref(),
        &forge_storage::settings::core_settings::THEME,
    )
    .await;
    assert!(
        result.is_err(),
        "queries after shutdown must error, not hang"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn new_database_files_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("a temporary database directory");
    let path = dir.path().join(forge_storage::DATABASE_FILE_NAME);
    let backend =
        forge_storage_sqlite::SqliteBackend::open(forge_storage_sqlite::OpenConfig::app_data(
            &common::sqlite_url(&path),
            &forge_paths::AppPaths::at(dir.path().to_path_buf()),
        ))
        .await
        .expect("open backend");
    backend
        .globals_repo()
        .set("written", Variant::Int(1), true)
        .await
        .expect("set must succeed");

    let modes: Vec<_> = [path.clone(), sibling(&path, "-wal"), sibling(&path, "-shm")]
        .iter()
        .map(|unit| {
            std::fs::metadata(unit)
                .expect("the database file exists")
                .permissions()
                .mode()
                & 0o777
        })
        .collect();
    backend.shutdown().await;
    assert_eq!(modes, [0o600; 3]);
}
