#![expect(clippy::expect_used, reason = "test fixtures")]
use std::path::{Path, PathBuf};

use forge_paths::{AppPaths, BACKUPS_DIR_NAME};
use forge_storage::{DATABASE_FILE_NAME, DataProvider, RESTORE_AGE_OUT_MARKER_FILE_NAME};
use forge_storage_sqlite::{
    OpenConfig, SqliteBackend, SqlitePools, SqliteStorageError, apply_migrations, connect_pools,
};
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

    async fn open_and_close(&self) {
        self.open().await.expect("open backend").shutdown().await;
    }
}

#[tokio::test]
async fn opening_after_a_restore_ages_out_live_platform_rows_before_it_returns() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    data.request_age_out(PRE_RESTORE_NAME);

    let backend = data.open().await.expect("open backend");
    let survivors = viewer_ids(&data.live_database()).await;
    backend.shutdown().await;

    assert_eq!(survivors, ["recent"]);
}

#[tokio::test]
async fn opening_without_a_restore_marker_leaves_old_platform_rows_to_the_retention_task() {
    let data = DataDir::with_stale_and_recent_viewers().await;

    let backend = data.open().await.expect("open backend");
    let survivors = viewer_ids(&data.live_database()).await;
    backend.shutdown().await;

    assert_eq!(survivors, ["recent", "stale"]);
}

#[tokio::test]
async fn opening_after_a_restore_scrubs_every_platform_row_from_the_pre_restore_copy() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    seed_database_with_one_recent_viewer(&data.pre_restore_database()).await;
    data.request_age_out(PRE_RESTORE_NAME);

    data.open_and_close().await;

    assert_eq!(
        viewer_ids(&data.pre_restore_database()).await,
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn a_settled_restore_age_out_removes_its_marker() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    seed_database_with_one_recent_viewer(&data.pre_restore_database()).await;
    data.request_age_out(PRE_RESTORE_NAME);

    data.open_and_close().await;

    assert!(!data.marker().exists());
}

#[tokio::test]
async fn a_marker_naming_a_missing_pre_restore_copy_is_removed() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    data.request_age_out(PRE_RESTORE_NAME);

    data.open_and_close().await;

    assert!(!data.marker().exists());
}

#[tokio::test]
async fn a_marker_naming_a_path_outside_the_backups_dir_never_touches_that_database() {
    let elsewhere = tempfile::tempdir().expect("an unrelated dir");
    let absolute = elsewhere.path().join("victim");
    for (pre_restore_name, naive_target) in [
        ("../outside", PathBuf::from("outside")),
        (
            "nested/inner",
            PathBuf::from(BACKUPS_DIR_NAME).join("nested").join("inner"),
        ),
        (absolute.to_str().expect("utf-8 path"), absolute.clone()),
    ] {
        let data = DataDir::with_stale_and_recent_viewers().await;
        std::fs::create_dir_all(data.path().join(BACKUPS_DIR_NAME)).expect("backups dir");
        let victim = data.path().join(&naive_target).join(DATABASE_FILE_NAME);
        seed_database_with_one_recent_viewer(&victim).await;
        data.request_age_out(pre_restore_name);

        data.open_and_close().await;

        assert_eq!(
            (viewer_ids(&victim).await, data.marker().exists()),
            (vec!["recent".to_owned()], false),
            "{pre_restore_name}"
        );
    }
}

#[tokio::test]
async fn a_pre_restore_copy_that_cannot_be_scrubbed_keeps_the_marker_without_failing_open() {
    let data = DataDir::with_stale_and_recent_viewers().await;
    let copy = data.pre_restore_database();
    std::fs::create_dir_all(copy.parent().expect("a parent dir")).expect("copy dir");
    std::fs::write(&copy, b"not a database").expect("unreadable copy");
    data.request_age_out(PRE_RESTORE_NAME);

    let opened = data.open().await;
    let opened_ok = opened.is_ok();
    if let Ok(backend) = opened {
        backend.shutdown().await;
    }

    assert_eq!((opened_ok, data.marker().exists()), (true, true));
}
