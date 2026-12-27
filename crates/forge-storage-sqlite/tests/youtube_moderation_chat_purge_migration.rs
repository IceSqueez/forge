#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;

use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use rstest::rstest;
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_PURGE: i64 = 80;
const NO_FLAGS: &str = r#"{"banned":false,"timed_out":false,"deleted":false}"#;
const BANNED: &str = r#"{"banned":true}"#;
const TIMED_OUT: &str = r#"{"timed_out":true}"#;
const DELETED: &str = r#"{"deleted":true}"#;
const SUPERCHAT_DETAIL: &str = r#"{"kind":"superchat","amount":"5.00"}"#;
const TEXT_SEGMENTS: &str = r#"[{"type":"text","text":"hi"}]"#;
const EMPTY_SEGMENTS: &str = "[]";

struct SeededDb {
    pool: SqlitePool,
    _dir: TempDir,
}

struct ChatRow {
    id: &'static str,
    source: &'static str,
    author_id: Option<&'static str>,
    is_event: bool,
    body_segments: &'static str,
    event_detail: Option<&'static str>,
    moderation: &'static str,
}

const PHANTOM: ChatRow = ChatRow {
    id: "row",
    source: "youtube",
    author_id: None,
    is_event: true,
    body_segments: EMPTY_SEGMENTS,
    event_detail: None,
    moderation: BANNED,
};

async fn db_at_previous_schema() -> SeededDb {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = common::database_url(&dir);
    let pool = connect(&url).await.expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_PURGE, &pool)
        .await
        .expect("the schema before the purge");
    SeededDb { pool, _dir: dir }
}

async fn insert_chat(pool: &SqlitePool, row: ChatRow) {
    sqlx::query(
        "INSERT INTO chat_history
            (id, event_id, source, received_at, author, author_id,
             body_segments, is_event, event_detail, moderation)
         VALUES (?, 'event', ?, 0, 'viewer', ?, ?, ?, ?, ?)",
    )
    .bind(row.id)
    .bind(row.source)
    .bind(row.author_id)
    .bind(row.body_segments)
    .bind(row.is_event)
    .bind(row.event_detail)
    .bind(row.moderation)
    .execute(pool)
    .await
    .expect("a chat row");
}

async fn chat_row_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM chat_history")
        .fetch_one(pool)
        .await
        .expect("chat rows")
}

#[rstest]
#[case::phantom_banned(PHANTOM, false)]
#[case::phantom_timed_out(ChatRow { moderation: TIMED_OUT, ..PHANTOM }, false)]
#[case::phantom_deleted(ChatRow { moderation: DELETED, ..PHANTOM }, false)]
#[case::twitch(ChatRow { source: "twitch", ..PHANTOM }, true)]
#[case::with_author(ChatRow { author_id: Some("UC123"), ..PHANTOM }, true)]
#[case::with_segments(ChatRow { body_segments: TEXT_SEGMENTS, ..PHANTOM }, true)]
#[case::superchat(ChatRow { event_detail: Some(SUPERCHAT_DETAIL), ..PHANTOM }, true)]
#[case::message(ChatRow { is_event: false, ..PHANTOM }, true)]
#[case::no_flags(ChatRow { moderation: NO_FLAGS, ..PHANTOM }, true)]
#[case::empty_moderation(ChatRow { moderation: "{}", ..PHANTOM }, true)]
#[tokio::test]
async fn purges_only_authorless_empty_youtube_moderation_event(
    #[case] row: ChatRow,
    #[case] kept: bool,
) {
    let db = db_at_previous_schema().await;
    insert_chat(&db.pool, row).await;

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(chat_row_count(&db.pool).await == 1, kept);
}
