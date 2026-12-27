#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeMap;

use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use rstest::rstest;
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_AUTHOR_IDENTITY: i64 = 50;

struct SeededDb {
    pool: SqlitePool,
    _dir: TempDir,
}

async fn db_at_previous_schema() -> SeededDb {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = common::database_url(&dir);
    let pool = connect(&url).await.expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_AUTHOR_IDENTITY, &pool)
        .await
        .expect("the schema before author identity");
    SeededDb { pool, _dir: dir }
}

async fn execute(pool: &SqlitePool, sql: &'static str) {
    sqlx::query(sql)
        .execute(pool)
        .await
        .expect("fixture statement");
}

async fn insert_viewer(pool: &SqlitePool, platform: &str, viewer_id: &str, username: &str) {
    sqlx::query(
        "INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
         VALUES (?, ?, ?, 0, 0)",
    )
    .bind(platform)
    .bind(viewer_id)
    .bind(username)
    .execute(pool)
    .await
    .expect("a viewer row");
}

async fn insert_chat(pool: &SqlitePool, id: &str, source: &str, author: &str) {
    sqlx::query(
        "INSERT INTO chat_history (id, event_id, source, received_at, author)
         VALUES (?, 'event', ?, 0, ?)",
    )
    .bind(id)
    .bind(source)
    .bind(author)
    .execute(pool)
    .await
    .expect("a chat row");
}

async fn insert_alias(pool: &SqlitePool, id: &str, viewer_id: &str, updated_at: &str) {
    sqlx::query(
        "INSERT INTO voice_aliases
            (id, viewer_id, viewer_name, engine_id, voice_id, created_at, updated_at)
         VALUES (?, ?, 'name', 'piper', 'voice', '2026-01-01 00:00:00', ?)",
    )
    .bind(id)
    .bind(viewer_id)
    .bind(updated_at)
    .execute(pool)
    .await
    .expect("an alias row");
}

async fn author_ids(pool: &SqlitePool) -> BTreeMap<String, Option<String>> {
    let rows: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT id, author_id FROM chat_history")
            .fetch_all(pool)
            .await
            .expect("chat rows");
    rows.into_iter().collect()
}

#[rstest]
#[case::unique_case_insensitive_match("twitch", "Alice", Some("111"))]
#[case::ambiguous_match("twitch", "bob", None)]
#[case::unmatched_author("twitch", "nobody", None)]
#[case::other_platform("youtube", "carol", None)]
#[tokio::test]
async fn backfills_author_id_only_for_single_viewer_match(
    #[case] source: &str,
    #[case] author: &str,
    #[case] expected: Option<&str>,
) {
    let db = db_at_previous_schema().await;
    insert_viewer(&db.pool, "twitch", "111", "alice").await;
    insert_viewer(&db.pool, "twitch", "222", "bob").await;
    insert_viewer(&db.pool, "twitch", "333", "BOB").await;
    insert_viewer(&db.pool, "kick", "444", "carol").await;
    insert_chat(&db.pool, "message", source, author).await;

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(
        author_ids(&db.pool).await.remove("message"),
        Some(expected.map(str::to_owned))
    );
}

async fn alias_ids(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar("SELECT id FROM voice_aliases ORDER BY id")
        .fetch_all(pool)
        .await
        .expect("alias ids")
}

#[tokio::test]
async fn dedupe_keeps_newest_alias_per_viewer() {
    let db = db_at_previous_schema().await;
    insert_alias(&db.pool, "v1-old", "v1", "2026-01-01 00:00:00").await;
    insert_alias(&db.pool, "v1-newest", "v1", "2026-03-01 00:00:00").await;
    insert_alias(&db.pool, "v1-middle", "v1", "2026-02-01 00:00:00").await;
    insert_alias(&db.pool, "v3-only", "v3", "2026-01-01 00:00:00").await;

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(alias_ids(&db.pool).await, ["v1-newest", "v3-only"]);
}

#[tokio::test]
async fn dedupe_keeps_later_row_when_timestamps_tie() {
    let db = db_at_previous_schema().await;
    insert_alias(&db.pool, "v2-first", "v2", "2026-05-01 00:00:00").await;
    insert_alias(&db.pool, "v2-later-row", "v2", "2026-05-01 00:00:00").await;

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(alias_ids(&db.pool).await, ["v2-later-row"]);
}

#[tokio::test]
async fn rejects_second_alias_for_same_viewer() {
    let db = db_at_previous_schema().await;
    apply_migrations(&db.pool).await.expect("migrate");
    let insert = |id: &'static str| {
        sqlx::query(
            "INSERT INTO voice_aliases
                (id, alias_key, engine_id, voice_id)
             VALUES (?, 'v1', 'piper', 'voice')",
        )
        .bind(id)
    };
    insert("first")
        .execute(&db.pool)
        .await
        .expect("first alias");

    let duplicate = insert("second").execute(&db.pool).await;

    let is_unique_violation = matches!(
        duplicate,
        Err(sqlx::Error::Database(ref error)) if error.is_unique_violation()
    );
    assert!(is_unique_violation, "got {duplicate:?}");
}

#[tokio::test]
async fn removes_retired_store_limit_setting() {
    let db = db_at_previous_schema().await;
    execute(
        &db.pool,
        "INSERT INTO settings (key, value) VALUES
            ('chat_history.store_limit', '5000'),
            ('chat_history.display_limit', '300')",
    )
    .await;

    apply_migrations(&db.pool).await.expect("migrate");

    let keys: Vec<String> =
        sqlx::query_scalar("SELECT key FROM settings WHERE key LIKE 'chat_history.%' ORDER BY key")
            .fetch_all(&db.pool)
            .await
            .expect("setting keys");
    assert_eq!(keys, ["chat_history.display_limit"]);
}
