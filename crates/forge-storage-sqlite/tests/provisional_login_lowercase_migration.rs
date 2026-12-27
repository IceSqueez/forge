#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeMap;

use forge_storage_sqlite::{MIGRATIONS, connect};
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_LOWERCASE: i64 = 85;
const VERSION_OF_LOWERCASE: i64 = 86;
const UNMAPPED_SINCE_MS: i64 = 1_000;

struct SeededDb {
    pool: SqlitePool,
    _dir: TempDir,
}

impl SeededDb {
    async fn at_previous_schema() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let pool = connect(&common::database_url(&dir))
            .await
            .expect("a database");
        MIGRATIONS
            .run_to(VERSION_BEFORE_LOWERCASE, &pool)
            .await
            .expect("the schema before lowercase logins");
        Self { pool, _dir: dir }
    }

    async fn migrate(&self) {
        MIGRATIONS
            .run_to(VERSION_OF_LOWERCASE, &self.pool)
            .await
            .expect("the lowercase-login migration");
    }

    async fn user_global(
        &self,
        platform: &str,
        user_id: &str,
        name: &str,
        value: &str,
        last_modified: i64,
    ) {
        sqlx::query(
            "INSERT INTO user_globals
                 (broadcaster_id, platform, user_id, name, value, type_tag, last_modified,
                  unmapped_since)
             VALUES ('broadcaster', ?, ?, ?, ?, 'string', ?, CASE WHEN ? = '' THEN ? END)",
        )
        .bind(platform)
        .bind(user_id)
        .bind(name)
        .bind(value)
        .bind(last_modified)
        .bind(platform)
        .bind(UNMAPPED_SINCE_MS)
        .execute(&self.pool)
        .await
        .expect("a user global row");
    }

    async fn user_globals(&self) -> BTreeMap<(String, String, String), String> {
        let rows: Vec<(String, String, String, String)> =
            sqlx::query_as("SELECT platform, user_id, name, value FROM user_globals")
                .fetch_all(&self.pool)
                .await
                .expect("user global rows");
        rows.into_iter()
            .map(|(platform, user_id, name, value)| ((platform, user_id, name), value))
            .collect()
    }
}

fn rows<const N: usize>(
    entries: [((&str, &str, &str), &str); N],
) -> BTreeMap<(String, String, String), String> {
    entries
        .into_iter()
        .map(|((platform, user_id, name), value)| {
            (
                (platform.to_owned(), user_id.to_owned(), name.to_owned()),
                value.to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn collapses_case_variants_to_newest_value() {
    let db = SeededDb::at_previous_schema().await;
    db.user_global("", "bob", "points", "older", 100).await;
    db.user_global("", "BOB", "points", "newest", 300).await;
    db.user_global("", "Bob", "points", "middle", 200).await;

    db.migrate().await;

    assert_eq!(
        db.user_globals().await,
        rows([(("", "bob", "points"), "newest")])
    );
}

#[tokio::test]
async fn keeps_later_row_when_timestamps_tie() {
    let db = SeededDb::at_previous_schema().await;
    db.user_global("", "Carl", "points", "first", 100).await;
    db.user_global("", "CARL", "points", "second", 100).await;

    db.migrate().await;

    assert_eq!(
        db.user_globals().await,
        rows([(("", "carl", "points"), "second")])
    );
}

#[tokio::test]
async fn lowercases_lone_mixed_case_login() {
    let db = SeededDb::at_previous_schema().await;
    db.user_global("", "Dana", "points", "1", 100).await;

    db.migrate().await;

    assert_eq!(
        db.user_globals().await,
        rows([(("", "dana", "points"), "1")])
    );
}

#[tokio::test]
async fn keeps_other_settings_of_same_login_separate() {
    let db = SeededDb::at_previous_schema().await;
    db.user_global("", "Dana", "points", "1", 100).await;
    db.user_global("", "dana", "title", "2", 300).await;

    db.migrate().await;

    assert_eq!(
        db.user_globals().await,
        rows([(("", "dana", "points"), "1"), (("", "dana", "title"), "2")])
    );
}

#[tokio::test]
async fn keeps_viewer_id_case_of_id_keyed_rows() {
    let db = SeededDb::at_previous_schema().await;
    db.user_global("youtube", "UCAbC", "points", "1", 100).await;
    db.user_global("youtube", "ucabc", "points", "2", 200).await;

    db.migrate().await;

    assert_eq!(
        db.user_globals().await,
        rows([
            (("youtube", "UCAbC", "points"), "1"),
            (("youtube", "ucabc", "points"), "2"),
        ])
    );
}
