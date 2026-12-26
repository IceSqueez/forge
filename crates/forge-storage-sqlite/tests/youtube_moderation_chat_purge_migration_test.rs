#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeSet;

use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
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
    id: "",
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

async fn surviving_ids(pool: &SqlitePool) -> BTreeSet<String> {
    sqlx::query_scalar("SELECT id FROM chat_history")
        .fetch_all(pool)
        .await
        .expect("chat rows")
        .into_iter()
        .collect()
}

#[tokio::test]
async fn purge_deletes_only_authorless_empty_youtube_moderation_events() {
    let db = db_at_previous_schema().await;
    let rows = [
        ChatRow {
            id: "phantom-banned",
            ..PHANTOM
        },
        ChatRow {
            id: "phantom-timed-out",
            moderation: TIMED_OUT,
            ..PHANTOM
        },
        ChatRow {
            id: "phantom-deleted",
            moderation: DELETED,
            ..PHANTOM
        },
        ChatRow {
            id: "twitch",
            source: "twitch",
            ..PHANTOM
        },
        ChatRow {
            id: "with-author",
            author_id: Some("UC123"),
            ..PHANTOM
        },
        ChatRow {
            id: "with-segments",
            body_segments: TEXT_SEGMENTS,
            ..PHANTOM
        },
        ChatRow {
            id: "superchat",
            event_detail: Some(SUPERCHAT_DETAIL),
            ..PHANTOM
        },
        ChatRow {
            id: "message",
            is_event: false,
            ..PHANTOM
        },
        ChatRow {
            id: "no-flags",
            moderation: NO_FLAGS,
            ..PHANTOM
        },
        ChatRow {
            id: "empty-moderation",
            moderation: "{}",
            ..PHANTOM
        },
    ];
    for row in rows {
        insert_chat(&db.pool, row).await;
    }

    apply_migrations(&db.pool).await.expect("migrate");

    let expected: BTreeSet<String> = [
        "twitch",
        "with-author",
        "with-segments",
        "superchat",
        "message",
        "no-flags",
        "empty-moderation",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(surviving_ids(&db.pool).await, expected);
}
