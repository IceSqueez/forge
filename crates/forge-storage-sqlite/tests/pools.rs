#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;

use std::time::Duration;

use forge_storage_sqlite::{SqlitePools, apply_migrations, connect_pools};
use tempfile::TempDir;

const DEADLINE: Duration = Duration::from_secs(30);

async fn file_pools() -> (SqlitePools, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let url = common::database_url(&dir);
    let pools = connect_pools(&url).await.unwrap();
    apply_migrations(pools.writer()).await.unwrap();
    (pools, dir)
}

const WAL_INDEX_HEADER_BYTES: usize = 100;
const WAL_INDEX_MX_FRAME_OFFSET: usize = 16;
const WAL_INDEX_BACKFILL_OFFSET: usize = 96;

fn wal_progress(db: &std::path::Path) -> (u32, u32) {
    use std::io::Read;

    let mut shm = std::fs::File::open(db.with_extension("db-shm")).unwrap();
    let mut header = [0_u8; WAL_INDEX_HEADER_BYTES];
    shm.read_exact(&mut header).unwrap();
    let field = |at: usize| u32::from_ne_bytes(header[at..at + 4].try_into().unwrap());
    (
        field(WAL_INDEX_MX_FRAME_OFFSET),
        field(WAL_INDEX_BACKFILL_OFFSET),
    )
}

mod reader {
    use super::*;

    async fn read_during_open_write() -> Result<Vec<String>, tokio::time::error::Elapsed> {
        let (pools, _dir) = file_pools().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('committed', 'v')")
            .execute(pools.writer())
            .await
            .unwrap();
        let mut open_write = pools.writer().begin().await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('uncommitted', 'v')")
            .execute(&mut *open_write)
            .await
            .unwrap();

        let keys = tokio::time::timeout(
            DEADLINE,
            sqlx::query_scalar(
                "SELECT key FROM settings WHERE key IN ('committed', 'uncommitted')",
            )
            .fetch_all(pools.reader()),
        )
        .await
        .map(Result::unwrap);

        open_write.rollback().await.unwrap();
        keys
    }

    #[tokio::test]
    async fn refuses_writes() {
        let (pools, _dir) = file_pools().await;

        let result = sqlx::query("INSERT INTO settings (key, value) VALUES ('k', 'v')")
            .execute(pools.reader())
            .await;

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn does_not_wait_for_open_write() {
        let keys = read_during_open_write().await;

        assert!(
            keys.is_ok(),
            "a read must not wait behind an open write transaction"
        );
    }

    #[tokio::test]
    async fn sees_only_committed_rows() {
        let keys = read_during_open_write().await;

        assert_eq!(keys.ok(), Some(vec!["committed".to_string()]));
    }
}

mod backend {
    use super::*;

    #[tokio::test]
    async fn checkpoints_wal_left_by_writer() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("forge.db");
        let _backend =
            common::sandboxed_backend_at(&common::sqlite_url(&db), common::TEST_KEY).await;

        let deadline = tokio::time::Instant::now() + DEADLINE;
        let mut progress = wal_progress(&db);
        while !(progress.0 > 0 && progress.1 == progress.0)
            && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
            progress = wal_progress(&db);
        }
        assert!(
            progress.0 > 0 && progress.1 == progress.0,
            "WAL frames {} / backfilled {}",
            progress.0,
            progress.1
        );
    }
}
