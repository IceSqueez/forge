#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use std::path::{Path, PathBuf};
use std::time::Duration;

use forge_storage_sqlite::{
    SqlitePools, apply_migrations, connect_pools, connect_pools_with_busy_timeout,
};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection, SqliteConnection, SqlitePool};
use tempfile::TempDir;

const SLOW_BUSY_TIMEOUT: Duration = Duration::from_secs(600);
const HANG_GUARD: Duration = Duration::from_secs(120);
const ROWS: i64 = 50;

fn wal_of(db: &Path) -> PathBuf {
    db.with_extension("db-wal")
}

fn wal_len(db: &Path) -> u64 {
    std::fs::metadata(wal_of(db)).map_or(0, |m| m.len())
}

async fn populated() -> (SqlitePools, PathBuf, TempDir) {
    populated_with(None).await
}

async fn populated_with(busy_timeout: Option<Duration>) -> (SqlitePools, PathBuf, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("forge.db");
    let url = common::sqlite_url(&db);
    let pools = match busy_timeout {
        Some(timeout) => connect_pools_with_busy_timeout(&url, timeout).await,
        None => connect_pools(&url).await,
    }
    .unwrap();
    apply_migrations(pools.writer()).await.unwrap();
    for i in 0..ROWS {
        sqlx::query("INSERT INTO settings (key, value) VALUES (?, 'v')")
            .bind(format!("k{i}"))
            .execute(pools.writer())
            .await
            .unwrap();
    }
    (pools, db, dir)
}

async fn row_count(db: &Path) -> i64 {
    let pool = SqlitePool::connect_with(SqliteConnectOptions::new().filename(db))
        .await
        .unwrap();
    let count = sqlx::query_scalar("SELECT COUNT(*) FROM settings WHERE key LIKE 'k%'")
        .fetch_one(&pool)
        .await
        .unwrap();
    pool.close().await;
    count
}

const CYCLES: usize = 40;

fn shm_of(db: &Path) -> PathBuf {
    db.with_extension("db-shm")
}

mod close {
    use super::*;

    async fn close_behind_reader_snapshot()
    -> (Result<(), tokio::time::error::Elapsed>, PathBuf, TempDir) {
        let (pools, db, dir) = populated_with(Some(SLOW_BUSY_TIMEOUT)).await;
        let mut foreign =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&db))
                .await
                .unwrap();
        let mut snapshot = foreign.begin().await.unwrap();
        let _: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settings")
            .fetch_one(&mut *snapshot)
            .await
            .unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('k_after', 'v')")
            .execute(pools.writer())
            .await
            .unwrap();

        let closed = tokio::time::timeout(HANG_GUARD, pools.close()).await;

        snapshot.rollback().await.unwrap();
        foreign.close().await.unwrap();
        (closed, db, dir)
    }

    #[tokio::test]
    async fn empties_wal() {
        let (pools, db, _dir) = populated().await;
        assert!(wal_len(&db) > 0, "fixture must leave frames in the WAL");

        pools.close().await;

        assert_eq!(wal_len(&db), 0);
    }

    #[tokio::test]
    async fn keeps_committed_rows() {
        let (pools, db, _dir) = populated().await;

        pools.close().await;

        assert_eq!(row_count(&db).await, ROWS);
    }

    #[tokio::test]
    async fn does_not_wait_for_reader_snapshot() {
        let (closed, _db, _dir) = close_behind_reader_snapshot().await;

        assert!(
            closed.is_ok(),
            "close must not wait for a reader's snapshot"
        );
    }

    #[tokio::test]
    async fn keeps_rows_committed_behind_reader_snapshot() {
        let (_closed, db, _dir) = close_behind_reader_snapshot().await;

        assert_eq!(row_count(&db).await, ROWS + 1);
    }

    #[tokio::test]
    async fn finishes_when_called_twice() {
        let (pools, _db, _dir) = populated().await;
        pools.close().await;

        let second = tokio::time::timeout(HANG_GUARD, pools.close()).await;

        assert!(second.is_ok(), "second close must finish");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn removes_wal_sidecar_files_on_every_cycle() {
        let mut leftovers = Vec::new();
        for cycle in 0..CYCLES {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("forge.db");
            let pools = connect_pools(&common::sqlite_url(&db)).await.unwrap();
            apply_migrations(pools.writer()).await.unwrap();
            sqlx::query("INSERT INTO settings (key, value) VALUES ('k', 'v')")
                .execute(pools.writer())
                .await
                .unwrap();
            let _: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settings")
                .fetch_one(pools.reader())
                .await
                .unwrap();

            pools.close().await;

            if wal_of(&db).exists() || shm_of(&db).exists() {
                leftovers.push(cycle);
            }
        }
        assert!(
            leftovers.is_empty(),
            "wal/shm files survived close in cycles {leftovers:?}"
        );
    }
}
