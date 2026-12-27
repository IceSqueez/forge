#![expect(clippy::expect_used, reason = "test fixtures")]
use std::path::{Path, PathBuf};

use forge_paths::{AppPaths, BACKUPS_DIR_NAME};
use forge_storage::{DATABASE_FILE_NAME, DataProvider, RESTORE_AGE_OUT_MARKER_FILE_NAME};
use forge_storage_sqlite::{
    OpenConfig, SqliteBackend, SqlitePools, SqliteStorageError, apply_migrations, connect_pools,
};
use rstest::rstest;
use sqlx::SqlitePool;
use tempfile::TempDir;
use time::{Duration, OffsetDateTime};

const PRE_RESTORE_NAME: &str = "forge-pre-restore-20261019-120000Z-abcdef";

fn epoch_ms(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000_000).expect("epoch milliseconds fit i64")
}

fn days_ago(days: i64) -> i64 {
    epoch_ms(OffsetDateTime::now_utc() - Duration::days(days))
}

fn url_of(database: &Path) -> String {
    format!("sqlite://{}", database.display())
}

async fn migrated_database(database: &Path) -> SqlitePools {
    std::fs::create_dir_all(database.parent().expect("a parent dir")).expect("database dir");
    let pools = connect_pools(&url_of(database)).await.expect("pools");
    apply_migrations(pools.writer()).await.expect("migrations");
    pools
}

async fn seed_viewer(db: &SqlitePool, viewer_id: &str, last_seen_at: i64) {
    sqlx::query(
        "INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
         VALUES ('twitch', ?1, ?1, ?2, ?2)",
    )
    .bind(viewer_id)
    .bind(last_seen_at)
    .execute(db)
    .await
    .expect("viewer row");
}

async fn seed_database_with_one_recent_viewer(database: &Path) {
    let db = migrated_database(database).await;
    seed_viewer(db.writer(), "recent", days_ago(1)).await;
    db.close().await;
}

async fn viewer_ids(database: &Path) -> Vec<String> {
    let db = SqlitePool::connect(&url_of(database))
        .await
        .expect("inspect pool");
    let ids = sqlx::query_scalar("SELECT viewer_id FROM viewers ORDER BY viewer_id")
        .fetch_all(&db)
        .await
        .expect("viewer ids");
    db.close().await;
    ids
}

struct DataDir {
    dir: TempDir,
}

impl DataDir {
    async fn with_stale_and_recent_viewers() -> Self {
        let data = Self {
            dir: tempfile::tempdir().expect("data dir"),
        };
        let db = migrated_database(&data.live_database()).await;
        seed_viewer(db.writer(), "stale", days_ago(31)).await;
        seed_viewer(db.writer(), "recent", days_ago(1)).await;
        db.close().await;
        data
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn live_database(&self) -> PathBuf {
        self.path().join(DATABASE_FILE_NAME)
    }

    fn marker(&self) -> PathBuf {
        self.path().join(RESTORE_AGE_OUT_MARKER_FILE_NAME)
    }

    fn pre_restore_database(&self) -> PathBuf {
        self.path()
            .join(BACKUPS_DIR_NAME)
            .join(PRE_RESTORE_NAME)
            .join(DATABASE_FILE_NAME)
    }

    fn request_age_out(&self, pre_restore_name: &str) {
        std::fs::write(self.marker(), pre_restore_name).expect("marker");
    }

    async fn open(&self) -> Result<SqliteBackend, SqliteStorageError> {
        SqliteBackend::open(OpenConfig::app_data(
            &url_of(&self.live_database()),
            &AppPaths::at(self.path().to_path_buf()),
        ))
        .await
    }

    fn unscrubbable_pre_restore_copy(&self) {
        let copy = self.pre_restore_database();
        std::fs::create_dir_all(copy.parent().expect("a parent dir")).expect("copy dir");
        std::fs::write(&copy, b"not a database").expect("unreadable copy");
    }

    async fn open_and_close(&self) {
        self.open().await.expect("open backend").shutdown().await;
    }
}

#[derive(Clone, Copy)]
enum OutsideTarget {
    ParentTraversal,
    Nested,
    Absolute,
}

struct OutsideMarker {
    _elsewhere: TempDir,
    pre_restore_name: String,
    victim: PathBuf,
}

impl OutsideMarker {
    async fn seeded(data: &DataDir, target: OutsideTarget) -> Self {
        let elsewhere = tempfile::tempdir().expect("an unrelated dir");
        let absolute = elsewhere.path().join("victim");
        let (pre_restore_name, naive_target) = match target {
            OutsideTarget::ParentTraversal => ("../outside".to_owned(), PathBuf::from("outside")),
            OutsideTarget::Nested => (
                "nested/inner".to_owned(),
                PathBuf::from(BACKUPS_DIR_NAME).join("nested").join("inner"),
            ),
            OutsideTarget::Absolute => (
                absolute.to_str().expect("utf-8 path").to_owned(),
                absolute.clone(),
            ),
        };
        std::fs::create_dir_all(data.path().join(BACKUPS_DIR_NAME)).expect("backups dir");
        let victim = data.path().join(&naive_target).join(DATABASE_FILE_NAME);
        seed_database_with_one_recent_viewer(&victim).await;
        Self {
            _elsewhere: elsewhere,
            pre_restore_name,
            victim,
        }
    }
}

#[derive(Clone, Copy)]
enum SettledMarker {
    Scrubbed,
    MissingCopy,
    OutsideBackups,
}

#[tokio::test]
async fn open_ages_out_live_rows_when_marker_present() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    data.request_age_out(PRE_RESTORE_NAME);

    let backend = data.open().await.expect("open backend");
    let survivors = viewer_ids(&data.live_database()).await;
    backend.shutdown().await;

    assert_eq!(survivors, ["recent"]);
}

#[tokio::test]
async fn open_keeps_old_rows_when_marker_absent() {
    let data = DataDir::with_stale_and_recent_viewers().await;

    let backend = data.open().await.expect("open backend");
    let survivors = viewer_ids(&data.live_database()).await;
    backend.shutdown().await;

    assert_eq!(survivors, ["recent", "stale"]);
}

#[tokio::test]
async fn open_scrubs_every_platform_row_from_pre_restore_copy() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    seed_database_with_one_recent_viewer(&data.pre_restore_database()).await;
    data.request_age_out(PRE_RESTORE_NAME);

    data.open_and_close().await;

    assert_eq!(
        viewer_ids(&data.pre_restore_database()).await,
        Vec::<String>::new()
    );
}

#[rstest]
#[case::scrubbed(SettledMarker::Scrubbed)]
#[case::missing_copy(SettledMarker::MissingCopy)]
#[case::outside_backups(SettledMarker::OutsideBackups)]
#[tokio::test]
async fn open_removes_settled_marker(#[case] marker: SettledMarker) {
    let data = DataDir::with_stale_and_recent_viewers().await;
    let _outside = match marker {
        SettledMarker::Scrubbed => {
            seed_database_with_one_recent_viewer(&data.pre_restore_database()).await;
            data.request_age_out(PRE_RESTORE_NAME);
            None
        }
        SettledMarker::MissingCopy => {
            data.request_age_out(PRE_RESTORE_NAME);
            None
        }
        SettledMarker::OutsideBackups => {
            let outside = OutsideMarker::seeded(&data, OutsideTarget::ParentTraversal).await;
            data.request_age_out(&outside.pre_restore_name);
            Some(outside)
        }
    };

    data.open_and_close().await;

    assert!(!data.marker().exists());
}

#[rstest]
#[case::parent_traversal(OutsideTarget::ParentTraversal)]
#[case::nested(OutsideTarget::Nested)]
#[case::absolute(OutsideTarget::Absolute)]
#[tokio::test]
async fn open_ignores_marker_outside_backups(#[case] target: OutsideTarget) {
    let data = DataDir::with_stale_and_recent_viewers().await;
    let outside = OutsideMarker::seeded(&data, target).await;
    data.request_age_out(&outside.pre_restore_name);

    data.open_and_close().await;

    assert_eq!(viewer_ids(&outside.victim).await, ["recent"]);
}

#[tokio::test]
async fn open_succeeds_when_pre_restore_copy_unscrubbable() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    data.unscrubbable_pre_restore_copy();
    data.request_age_out(PRE_RESTORE_NAME);

    let opened = data.open().await;

    assert!(opened.is_ok(), "open failed: {:?}", opened.as_ref().err());
    if let Ok(backend) = opened {
        backend.shutdown().await;
    }
}

#[tokio::test]
async fn open_keeps_marker_when_pre_restore_copy_unscrubbable() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    data.unscrubbable_pre_restore_copy();
    data.request_age_out(PRE_RESTORE_NAME);

    data.open_and_close().await;

    assert!(data.marker().exists());
}
