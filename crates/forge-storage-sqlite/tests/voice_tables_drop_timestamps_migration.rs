#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;

use forge_storage_sqlite::{MIGRATIONS, connect};
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_DROP: i64 = 73;
const VERSION_OF_DROP: i64 = 74;
const STAMP: &str = "2026-10-01T12:00:00Z";

async fn seeded(dir: &TempDir) -> SqlitePool {
    let pool = connect(&common::database_url(dir))
        .await
        .expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_DROP, &pool)
        .await
        .expect("the schema before the drop");
    sqlx::query(
        "INSERT INTO voice_aliases (id, alias_key, viewer_name, engine_id, voice_id, pitch_semitones, rate_multiplier, state, created_at, updated_at)
         VALUES ('alias-1', 'twitch:42', 'ann', 'piper', 'amy', 1.5, 0.75, 'Active', ?, ?)",
    )
    .bind(STAMP)
    .bind(STAMP)
    .execute(&pool)
    .await
    .expect("a seeded alias");
    sqlx::query(
        "UPDATE ignore_profile
         SET excluded_voice_ids = '[\"v1\"]', excluded_locales = '[\"de\"]', updated_at = ?
         WHERE id = 1",
    )
    .bind(STAMP)
    .execute(&pool)
    .await
    .expect("a seeded ignore profile");
    pool
}

async fn columns(pool: &SqlitePool, table: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
        .bind(table)
        .fetch_all(pool)
        .await
        .expect("the columns")
}

async fn migrated(dir: &TempDir) -> SqlitePool {
    let pool = seeded(dir).await;
    MIGRATIONS
        .run_to(VERSION_OF_DROP, &pool)
        .await
        .expect("migrate through the drop");
    pool
}

#[tokio::test]
async fn drops_alias_timestamp_columns() {
    let dir = TempDir::new().expect("a temporary directory");
    let pool = migrated(&dir).await;

    let stamps_left = columns(&pool, "voice_aliases")
        .await
        .iter()
        .any(|column| column == "created_at" || column == "updated_at");

    assert!(!stamps_left);
}

#[tokio::test]
async fn keeps_other_alias_fields() {
    let dir = TempDir::new().expect("a temporary directory");
    let pool = migrated(&dir).await;

    let alias: (String, String, String, String, f64, f64, String) = sqlx::query_as(
        "SELECT alias_key, viewer_name, engine_id, voice_id, pitch_semitones, rate_multiplier, state FROM voice_aliases WHERE id = 'alias-1'",
    )
    .fetch_one(&pool)
    .await
    .expect("the alias");

    assert_eq!(
        alias,
        (
            "twitch:42".to_owned(),
            "ann".to_owned(),
            "piper".to_owned(),
            "amy".to_owned(),
            1.5,
            0.75,
            "Active".to_owned()
        )
    );
}

#[tokio::test]
async fn drops_ignore_profile_timestamp_column() {
    let dir = TempDir::new().expect("a temporary directory");
    let pool = migrated(&dir).await;

    assert_eq!(
        columns(&pool, "ignore_profile").await,
        ["id", "excluded_voice_ids", "excluded_locales"]
    );
}

#[tokio::test]
async fn keeps_ignore_profile_lists() {
    let dir = TempDir::new().expect("a temporary directory");
    let pool = migrated(&dir).await;

    let lists: (String, String) = sqlx::query_as(
        "SELECT excluded_voice_ids, excluded_locales FROM ignore_profile WHERE id = 1",
    )
    .fetch_one(&pool)
    .await
    .expect("the ignore profile");

    assert_eq!(lists, ("[\"v1\"]".to_owned(), "[\"de\"]".to_owned()));
}
