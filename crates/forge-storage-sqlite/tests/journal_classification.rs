#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use common::TEST_KEY;

use std::path::PathBuf;

use forge_storage::StorageError;
use forge_storage_sqlite::classify_journal as classify;
use forge_storage_sqlite::{
    BASELINE_VERSION, JournalState, MIGRATIONS, OpenConfig, SqliteBackend, SqliteStorageError,
};
use sqlx::SqlitePool;
use tempfile::TempDir;

const PRE_BASELINE_HEAD: i64 = 44;

struct Workspace {
    dir: TempDir,
}

impl Workspace {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("a temporary data dir"),
        }
    }

    fn db(&self) -> PathBuf {
        self.dir.path().join("forge.db")
    }

    fn url(&self) -> String {
        format!("sqlite://{}", self.db().display())
    }

    async fn open(&self) -> Result<SqliteBackend, SqliteStorageError> {
        SqliteBackend::open(OpenConfig::fixed_key(
            &self.url(),
            TEST_KEY,
            self.dir.path().join("media"),
        ))
        .await
    }

    async fn reconnect(&self) -> SqlitePool {
        forge_storage_sqlite::connect(&self.url())
            .await
            .expect("reconnect")
    }
}

async fn execute(pool: &SqlitePool, sql: &'static str) {
    sqlx::query(sql)
        .execute(pool)
        .await
        .expect("fixture statement");
}

async fn pre_baseline_journal(pool: &SqlitePool) {
    execute(
        pool,
        "CREATE TABLE _sqlx_migrations (
            version BIGINT PRIMARY KEY,
            description TEXT NOT NULL,
            installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            success BOOLEAN NOT NULL,
            checksum BLOB NOT NULL,
            execution_time BIGINT NOT NULL
        )",
    )
    .await;
    for version in 1..=PRE_BASELINE_HEAD {
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (?, 'earlier', 1, X'00', 0)",
        )
        .bind(version)
        .execute(pool)
        .await
        .expect("journal row");
    }
    execute(
        pool,
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT)",
    )
    .await;
}

async fn classify_pool(pool: &SqlitePool) -> Result<JournalState, SqliteStorageError> {
    let mut conn = pool.acquire().await.expect("a connection");
    classify(&mut conn).await
}

mod classify {
    use super::*;

    #[tokio::test]
    async fn returns_empty_for_new_file() {
        let workspace = Workspace::new();
        let pool = workspace.reconnect().await;

        assert_eq!(
            classify_pool(&pool).await.expect("classify"),
            JournalState::Empty
        );
    }

    #[tokio::test]
    async fn returns_current_after_baseline() {
        let workspace = Workspace::new();
        let pool = workspace.reconnect().await;
        forge_storage_sqlite::apply_migrations(&pool)
            .await
            .expect("baseline");

        assert_eq!(
            classify_pool(&pool).await.expect("classify"),
            JournalState::Current
        );
    }

    #[tokio::test]
    async fn returns_pre_baseline_with_last_version() {
        let workspace = Workspace::new();
        let pool = workspace.reconnect().await;
        pre_baseline_journal(&pool).await;

        assert_eq!(
            classify_pool(&pool).await.expect("classify"),
            JournalState::PreBaseline {
                found: PRE_BASELINE_HEAD as u32
            }
        );
    }

    #[tokio::test]
    async fn rejects_failed_journal_row() {
        let workspace = Workspace::new();
        let pool = workspace.reconnect().await;
        pre_baseline_journal(&pool).await;
        execute(
            &pool,
            "UPDATE _sqlx_migrations SET success = 0 WHERE version = 30",
        )
        .await;

        let result = classify_pool(&pool).await;

        assert!(matches!(
            result,
            Err(SqliteStorageError::UnrecognizedJournal { .. })
        ));
    }

    #[tokio::test]
    async fn rejects_forge_tables_without_journal() {
        let workspace = Workspace::new();
        let pool = workspace.reconnect().await;
        execute(
            &pool,
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT)",
        )
        .await;

        let result = classify_pool(&pool).await;

        assert!(matches!(
            result,
            Err(SqliteStorageError::UnrecognizedJournal { .. })
        ));
    }
}

mod open {
    use super::*;

    #[tokio::test]
    async fn refuses_pre_baseline_database_with_found_version() {
        let workspace = Workspace::new();
        let pool = workspace.reconnect().await;
        pre_baseline_journal(&pool).await;
        pool.close().await;

        let result = workspace.open().await.err();

        assert!(matches!(
            result,
            Some(SqliteStorageError::PreBaselineSchema { found }) if i64::from(found) == PRE_BASELINE_HEAD
        ));
    }

    #[tokio::test]
    async fn journals_baseline_with_every_later_migration() {
        let workspace = Workspace::new();

        drop(workspace.open().await.expect("open a new database"));

        let pool = workspace.reconnect().await;
        let versions: Vec<i64> =
            sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
                .fetch_all(&pool)
                .await
                .expect("read the journal");
        let expected: Vec<i64> = MIGRATIONS
            .iter()
            .map(|migration| migration.version)
            .filter(|version| *version >= BASELINE_VERSION)
            .collect();
        assert_eq!(versions, expected);
    }
}

mod refusal {
    use super::*;

    #[test]
    fn pre_baseline_converts_to_pre_baseline_schema_storage_error() {
        let converted = StorageError::from(SqliteStorageError::PreBaselineSchema { found: 44 });

        assert!(matches!(
            converted,
            StorageError::PreBaselineSchema { found: 44 }
        ));
    }

    #[test]
    fn unrecognized_journal_converts_to_migration_storage_error() {
        let converted = StorageError::from(SqliteStorageError::UnrecognizedJournal {
            reason: "gap".to_owned(),
        });

        assert!(matches!(converted, StorageError::Migration { .. }));
    }
}
