#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::TEST_KEY;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use forge_storage::{
    CredentialId, CredentialsRepo, DataProvider, EXPECTED_SCHEMA_VERSION, StoredDatabase,
    StoredSchema,
};
use forge_storage_sqlite::{
    OpenConfig, SqliteBackend, SqliteCredentialsRepo, SqliteStorageError, apply_migrations,
    connect_pools, inspect_database_file, read_applied_schema_version,
};
use tempfile::TempDir;

fn url_of(db: &Path) -> String {
    common::sqlite_url(db)
}

fn db_in(dir: &TempDir) -> PathBuf {
    dir.path().join("forge.db")
}

fn entries(dir: &TempDir) -> BTreeSet<String> {
    std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn migrate_and_shut_down(dir: &TempDir) {
    let db = db_in(dir);
    let media = dir.path().join("media");
    runtime().block_on(async {
        let backend = SqliteBackend::open(OpenConfig::fixed_key(&url_of(&db), TEST_KEY, media))
            .await
            .unwrap();
        backend.shutdown().await;
    });
}

fn inspected(db: &Path) -> StoredDatabase {
    inspect_database_file(db).unwrap().unwrap()
}

fn with_unrelated_table(db: &Path) {
    runtime().block_on(async {
        let pools = connect_pools(&url_of(db)).await.unwrap();
        sqlx::query("CREATE TABLE unrelated (id INTEGER PRIMARY KEY)")
            .execute(pools.writer())
            .await
            .unwrap();
        pools.close().await;
    });
}

mod read_version {
    use super::*;

    #[test]
    fn returns_none_when_file_missing() {
        let dir = tempfile::tempdir().unwrap();

        assert!(matches!(
            read_applied_schema_version(&db_in(&dir)),
            Ok(None)
        ));
    }

    #[test]
    fn creates_nothing_when_file_missing() {
        let dir = tempfile::tempdir().unwrap();

        read_applied_schema_version(&db_in(&dir)).unwrap();

        assert!(entries(&dir).is_empty());
    }

    #[test]
    fn returns_none_without_journal() {
        let dir = tempfile::tempdir().unwrap();
        let db = db_in(&dir);
        with_unrelated_table(&db);

        assert!(matches!(read_applied_schema_version(&db), Ok(None)));
    }

    #[test]
    fn returns_expected_version_after_migration() {
        let dir = tempfile::tempdir().unwrap();
        migrate_and_shut_down(&dir);

        let found = read_applied_schema_version(&db_in(&dir));

        assert!(matches!(found, Ok(Some(v)) if v == EXPECTED_SCHEMA_VERSION));
    }

    #[test]
    fn sees_version_committed_only_in_wal() {
        let dir = tempfile::tempdir().unwrap();
        let db = db_in(&dir);
        let rt = runtime();
        let pools = rt.block_on(async {
            let pools = connect_pools(&url_of(&db)).await.unwrap();
            apply_migrations(pools.writer()).await.unwrap();
            pools
        });
        let wal_len = std::fs::metadata(db.with_extension("db-wal"))
            .unwrap()
            .len();
        assert!(wal_len > 0);

        let found = read_applied_schema_version(&db);

        assert!(matches!(found, Ok(Some(v)) if v == EXPECTED_SCHEMA_VERSION));
        rt.block_on(pools.close());
    }

    #[test]
    fn leaves_main_file_untouched() {
        let dir = tempfile::tempdir().unwrap();
        migrate_and_shut_down(&dir);
        let db = db_in(&dir);
        let snapshot = |db: &Path| {
            (
                std::fs::read(db).unwrap(),
                std::fs::metadata(db).unwrap().modified().unwrap(),
            )
        };
        let before = snapshot(&db);

        read_applied_schema_version(&db).unwrap();

        assert_eq!(snapshot(&db), before);
    }

    #[test]
    fn returns_error_for_garbage_file() {
        let dir = tempfile::tempdir().unwrap();
        let db = db_in(&dir);
        std::fs::write(
            &db,
            b"this is definitely not a sqlite database file, ".repeat(64),
        )
        .unwrap();

        let found = read_applied_schema_version(&db);

        assert!(matches!(found, Err(SqliteStorageError::Sqlx(_))));
    }
}

mod inspect {
    use super::*;

    #[test]
    fn returns_none_when_file_missing() {
        let dir = tempfile::tempdir().unwrap();

        assert!(matches!(inspect_database_file(&db_in(&dir)), Ok(None)));
    }

    #[test]
    fn creates_nothing_when_file_missing() {
        let dir = tempfile::tempdir().unwrap();

        inspect_database_file(&db_in(&dir)).unwrap();

        assert!(entries(&dir).is_empty());
    }

    #[test]
    fn reports_migrated_database_as_current() {
        let dir = tempfile::tempdir().unwrap();
        migrate_and_shut_down(&dir);

        assert_eq!(
            inspected(&db_in(&dir)).schema,
            StoredSchema::Current {
                version: EXPECTED_SCHEMA_VERSION
            }
        );
    }

    #[test]
    fn reports_no_credentials_when_none_stored() {
        let dir = tempfile::tempdir().unwrap();
        migrate_and_shut_down(&dir);

        assert!(!inspected(&db_in(&dir)).holds_credentials);
    }

    #[test]
    fn reports_credentials_once_one_stored() {
        let dir = tempfile::tempdir().unwrap();
        migrate_and_shut_down(&dir);
        runtime().block_on(async {
            let pools = connect_pools(&url_of(&db_in(&dir))).await.unwrap();
            SqliteCredentialsRepo::new(pools.clone(), TEST_KEY)
                .store(&CredentialId::new("twitch:broadcaster"), "token")
                .await
                .unwrap();
            pools.close().await;
        });

        assert!(inspected(&db_in(&dir)).holds_credentials);
    }

    #[test]
    fn reports_journal_without_baseline_as_pre_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let db = db_in(&dir);
        runtime().block_on(async {
            let pools = connect_pools(&url_of(&db)).await.unwrap();
            sqlx::query(
                "CREATE TABLE _sqlx_migrations (
                    version BIGINT PRIMARY KEY,
                    description TEXT NOT NULL,
                    installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    success BOOLEAN NOT NULL,
                    checksum BLOB NOT NULL,
                    execution_time BIGINT NOT NULL
                )",
            )
            .execute(pools.writer())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
                 VALUES (44, 'earlier', 1, X'00', 0)",
            )
            .execute(pools.writer())
            .await
            .unwrap();
            pools.close().await;
        });

        assert_eq!(
            inspected(&db).schema,
            StoredSchema::PreBaseline { found: 44 }
        );
    }

    #[test]
    fn reports_tables_without_journal_as_unrecognized() {
        let dir = tempfile::tempdir().unwrap();
        let db = db_in(&dir);
        with_unrelated_table(&db);

        assert_eq!(inspected(&db).schema, StoredSchema::Unrecognized);
    }
}
