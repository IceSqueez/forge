#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use forge_storage::ViewerRepo;
use forge_storage_sqlite::{
    MIGRATIONS, SqlitePools, SqliteViewerRepo, apply_migrations, connect_pools,
};
use forge_types::PlatformId;
use tempfile::TempDir;

const VERSION_BEFORE_DROP: i64 = 52;
const FIRST_SEEN_MS: i64 = 1_700_000_000_000;
const LAST_SEEN_MS: i64 = 1_700_000_500_000;

async fn migrated_from_previous_schema() -> (SqlitePools, TempDir) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = common::database_url(&dir);
    let pools = connect_pools(&url).await.expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_DROP, pools.writer())
        .await
        .expect("the schema before the drop");
    sqlx::query(
        "INSERT INTO viewers
            (platform, viewer_id, username, first_seen_at, last_seen_at, message_count, custom_greeting)
         VALUES ('twitch', '42', 'ann', ?, ?, 17, 1)",
    )
    .bind(FIRST_SEEN_MS)
    .bind(LAST_SEEN_MS)
    .execute(pools.writer())
    .await
    .expect("a viewer row with a counter");
    apply_migrations(pools.writer()).await.expect("migrate");
    (pools, dir)
}

#[tokio::test]
async fn drops_message_count_column() {
    let (pools, _dir) = migrated_from_previous_schema().await;

    let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('viewers')")
        .fetch_all(pools.writer())
        .await
        .expect("columns");

    assert!(!columns.iter().any(|name| name == "message_count"));
}

#[tokio::test]
async fn keeps_other_viewer_fields() {
    let (pools, _dir) = migrated_from_previous_schema().await;

    let viewer = SqliteViewerRepo::new(pools)
        .get(PlatformId::Twitch, "42")
        .await
        .expect("read")
        .expect("the existing viewer");

    assert_eq!(
        (
            viewer.username.as_str(),
            viewer.first_seen_at.unix_timestamp(),
            viewer.last_seen_at.unix_timestamp(),
        ),
        (
            "ann",
            FIRST_SEEN_MS / common::MILLIS_PER_SECOND,
            LAST_SEEN_MS / common::MILLIS_PER_SECOND,
        )
    );
}
