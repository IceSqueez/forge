#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeMap;

use forge_storage_sqlite::{MIGRATIONS, connect};
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_ID_KEYS: i64 = 84;
const VERSION_OF_ID_KEYS: i64 = 85;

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
            .run_to(VERSION_BEFORE_ID_KEYS, &pool)
            .await
            .expect("the schema before id keys");
        Self { pool, _dir: dir }
    }

    async fn migrate(&self) {
        MIGRATIONS
            .run_to(VERSION_OF_ID_KEYS, &self.pool)
            .await
            .expect("the id-key migration");
    }

    async fn viewer(&self, platform: &str, viewer_id: &str, username: &str) {
        sqlx::query(
            "INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
             VALUES (?, ?, ?, 0, 0)",
        )
        .bind(platform)
        .bind(viewer_id)
        .bind(username)
        .execute(&self.pool)
        .await
        .expect("a viewer row");
    }

    async fn user_global(&self, user_id: &str, value: &str, last_modified: i64) {
        sqlx::query(
            "INSERT INTO user_globals
                 (broadcaster_id, user_id, name, value, type_tag, last_modified)
             VALUES ('broadcaster', ?, 'points', ?, 'int', ?)",
        )
        .bind(user_id)
        .bind(value)
        .bind(last_modified)
        .execute(&self.pool)
        .await
        .expect("a user global row");
    }

    async fn alias(&self, id: &str, alias_key: &str) {
        sqlx::query(
            "INSERT INTO voice_aliases (id, alias_key, viewer_name, engine_id, voice_id)
             VALUES (?, ?, 'name', 'piper', 'voice')",
        )
        .bind(id)
        .bind(alias_key)
        .execute(&self.pool)
        .await
        .expect("an alias row");
    }

    async fn user_globals(&self) -> BTreeMap<(String, String), (String, bool)> {
        let rows: Vec<(String, String, String, Option<i64>)> =
            sqlx::query_as("SELECT platform, user_id, value, unmapped_since FROM user_globals")
                .fetch_all(&self.pool)
                .await
                .expect("user global rows");
        rows.into_iter()
            .map(|(platform, user_id, value, unmapped_since)| {
                ((platform, user_id), (value, unmapped_since.is_some()))
            })
            .collect()
    }

    async fn aliases(&self) -> BTreeMap<String, (String, bool)> {
        let rows: Vec<(String, String, Option<i64>)> =
            sqlx::query_as("SELECT id, alias_key, unmapped_since FROM voice_aliases")
                .fetch_all(&self.pool)
                .await
                .expect("alias rows");
        rows.into_iter()
            .map(|(id, alias_key, unmapped_since)| (id, (alias_key, unmapped_since.is_some())))
            .collect()
    }
}

fn row<K: Ord, const N: usize>(entries: [(K, (&str, bool)); N]) -> BTreeMap<K, (String, bool)> {
    entries
        .into_iter()
        .map(|(key, (text, provisional))| (key, (text.to_owned(), provisional)))
        .collect()
}

fn global_key(platform: &str, user_id: &str) -> (String, String) {
    (platform.to_owned(), user_id.to_owned())
}

#[tokio::test]
async fn a_user_global_whose_login_names_exactly_one_viewer_moves_onto_that_viewers_id() {
    let db = SeededDb::at_previous_schema().await;
    db.viewer("kick", "k-1", "Alice").await;
    db.user_global("alice", "1", 0).await;

    db.migrate().await;

    assert_eq!(
        db.user_globals().await,
        row([(global_key("kick", "k-1"), ("1", false))])
    );
}

#[tokio::test]
async fn a_user_global_whose_login_is_ambiguous_or_unknown_stays_provisional_under_its_login() {
    let db = SeededDb::at_previous_schema().await;
    db.viewer("twitch", "t-1", "dup").await;
    db.viewer("kick", "k-1", "DUP").await;
    db.user_global("dup", "1", 0).await;
    db.user_global("nobody", "2", 0).await;

    db.migrate().await;

    assert_eq!(
        db.user_globals().await,
        row([
            (global_key("", "dup"), ("1", true)),
            (global_key("", "nobody"), ("2", true)),
        ])
    );
}

#[tokio::test]
async fn case_variant_logins_of_one_viewer_collapse_to_the_newest_value() {
    let db = SeededDb::at_previous_schema().await;
    db.viewer("twitch", "t-1", "bob").await;
    db.user_global("bob", "older", 100).await;
    db.user_global("BOB", "newest", 300).await;
    db.user_global("Bob", "middle", 200).await;

    db.migrate().await;

    assert_eq!(
        db.user_globals().await,
        row([(global_key("twitch", "t-1"), ("newest", false))])
    );
}

#[tokio::test]
async fn an_alias_already_keyed_by_a_known_viewer_id_is_kept_as_is() {
    let db = SeededDb::at_previous_schema().await;
    db.viewer("twitch", "42", "alice").await;
    db.alias("a", "twitch:42").await;

    db.migrate().await;

    assert_eq!(
        db.aliases().await,
        row([("a".to_owned(), ("twitch:42", false))])
    );
}

#[tokio::test]
async fn an_alias_naming_exactly_one_viewer_in_its_scope_is_rekeyed_to_that_viewers_id() {
    let db = SeededDb::at_previous_schema().await;
    db.viewer("twitch", "t-1", "Alice").await;
    db.viewer("twitch", "t-2", "dup").await;
    db.viewer("kick", "k-2", "dup").await;
    db.alias("unscoped", "alice").await;
    db.alias("scoped", "kick:DUP").await;

    db.migrate().await;

    assert_eq!(
        db.aliases().await,
        row([
            ("scoped".to_owned(), ("kick:k-2", false)),
            ("unscoped".to_owned(), ("twitch:t-1", false)),
        ])
    );
}

#[tokio::test]
async fn an_alias_that_is_ambiguous_unknown_or_whose_target_is_taken_stays_provisional_under_its_key()
 {
    let db = SeededDb::at_previous_schema().await;
    db.viewer("twitch", "t-1", "dup").await;
    db.viewer("kick", "k-1", "dup").await;
    db.viewer("twitch", "t-2", "eve").await;
    db.alias("ambiguous", "dup").await;
    db.alias("unknown", "twitch:nobody").await;
    db.alias("owner", "twitch:t-2").await;
    db.alias("blocked", "eve").await;

    db.migrate().await;

    assert_eq!(
        db.aliases().await,
        row([
            ("ambiguous".to_owned(), ("dup", true)),
            ("blocked".to_owned(), ("eve", true)),
            ("owner".to_owned(), ("twitch:t-2", false)),
            ("unknown".to_owned(), ("twitch:nobody", true)),
        ])
    );
}

#[tokio::test]
async fn two_aliases_converging_on_one_viewer_both_stay_provisional() {
    let db = SeededDb::at_previous_schema().await;
    db.viewer("twitch", "t-1", "frank").await;
    db.alias("unscoped", "frank").await;
    db.alias("scoped", "twitch:Frank").await;

    db.migrate().await;

    assert_eq!(
        db.aliases().await,
        row([
            ("scoped".to_owned(), ("twitch:Frank", true)),
            ("unscoped".to_owned(), ("frank", true)),
        ])
    );
}
