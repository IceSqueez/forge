#![expect(clippy::unwrap_used, reason = "test fixtures")]
use std::collections::BTreeMap;
use std::sync::Arc;

use forge_events::{Event, EventSource};
use forge_storage::{ChatHistoryRepo, EventLogRepo, HistoryRepo, ViewerMessage, ViewerRepo};
use forge_storage_sqlite::{
    SqliteChatHistoryRepo, SqliteEventLogRepo, SqliteHistoryRepo, SqliteViewerRepo,
};
use forge_types::{
    ActionId, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome, ModerationMarks,
    PlatformId, UnifiedChatRow,
};
use rstest::rstest;
use sqlx::SqlitePool;
use time::OffsetDateTime;

use crate::common;

const TWO_STATEMENTS: usize = 257;
const POISON: &str = "poison";

async fn count(pool: &SqlitePool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn poison(pool: &SqlitePool, table: &str, column: &str, value: &str) {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TRIGGER poison_{table} BEFORE INSERT ON {table}
         WHEN NEW.{column} = '{value}'
         BEGIN SELECT RAISE(ABORT, 'poisoned row'); END"
    )))
    .execute(pool)
    .await
    .unwrap();
}

fn events(n: usize) -> Vec<Arc<Event>> {
    (0..n)
        .map(|_| {
            Arc::new(Event::new(
                EventSource::Core,
                "batch.row",
                serde_json::Value::Null,
            ))
        })
        .collect()
}

fn chat_row(id: &str, author: &str) -> UnifiedChatRow {
    UnifiedChatRow {
        id: id.to_string(),
        event_id: EventId::new(),
        source: PlatformId::Twitch,
        received_at: OffsetDateTime::now_utc(),
        author: author.to_string(),
        author_id: None,
        author_color: None,
        body_segments: vec![],
        badges: vec![],
        is_event: false,
        event_detail: None,
        moderation: ModerationMarks::default(),
    }
}

fn run(action_id: ActionId) -> ExecutionContext {
    ExecutionContext {
        action_id,
        metadata: ExecutionMetadata::QuickAction {
            builtin_id: "obs".to_string(),
            label: "run".to_string(),
        },
        arg_stack_snapshot: BTreeMap::new(),
        started_at: OffsetDateTime::now_utc(),
        completed_at: None,
        telemetry: Vec::new(),
        outcome: ExecutionOutcome::Success,
        data_origin: forge_types::DataOrigin::Unattributed,
    }
}

fn message(viewer_id: &str, username: &str) -> ViewerMessage {
    ViewerMessage {
        platform: PlatformId::Twitch,
        viewer_id: viewer_id.to_string(),
        username: username.to_string(),
    }
}

#[rstest]
#[case::one(1)]
#[case::two_below_boundary(TWO_STATEMENTS - 2)]
#[case::one_below_boundary(TWO_STATEMENTS - 1)]
#[case::at_boundary(TWO_STATEMENTS)]
#[case::many(2_049)]
#[tokio::test]
async fn event_batch_stores_every_row_across_statement_boundaries(#[case] rows: usize) {
    let pools = common::migrated_pools().await;
    let repo = SqliteEventLogRepo::new(pools.clone());

    repo.insert_batch(&events(rows)).await.unwrap();

    assert_eq!(count(pools.writer(), "event_log").await, rows as i64);
}

mod batch_with_failing_row_stores_nothing {
    use super::*;

    #[tokio::test]
    async fn event_log() {
        let pools = common::migrated_pools().await;
        poison(pools.writer(), "event_log", "kind", POISON).await;
        let mut batch = events(TWO_STATEMENTS);
        batch.push(Arc::new(Event::new(
            EventSource::Core,
            POISON,
            serde_json::Value::Null,
        )));

        let result = SqliteEventLogRepo::new(pools.clone())
            .insert_batch(&batch)
            .await;

        assert_eq!(
            (result.is_err(), count(pools.writer(), "event_log").await),
            (true, 0)
        );
    }

    #[tokio::test]
    async fn chat_history() {
        let pools = common::migrated_pools().await;
        poison(pools.writer(), "chat_history", "id", POISON).await;
        let mut batch: Vec<UnifiedChatRow> = (0..TWO_STATEMENTS)
            .map(|i| chat_row(&format!("m{i}"), "bob"))
            .collect();
        batch.push(chat_row(POISON, "bob"));

        let result = SqliteChatHistoryRepo::new(pools.clone())
            .append_batch(&batch)
            .await;

        assert_eq!(
            (result.is_err(), count(pools.writer(), "chat_history").await),
            (true, 0)
        );
    }

    #[tokio::test]
    async fn action_history() {
        let pools = common::migrated_pools().await;
        let failing = ActionId::new();
        poison(
            pools.writer(),
            "action_history",
            "action_id",
            &failing.to_string(),
        )
        .await;
        let mut batch: Vec<ExecutionContext> =
            (0..TWO_STATEMENTS).map(|_| run(ActionId::new())).collect();
        batch.push(run(failing));

        let result = SqliteHistoryRepo::new(pools.clone())
            .save_batch(&batch)
            .await;

        assert_eq!(
            (
                result.is_err(),
                count(pools.writer(), "action_history").await
            ),
            (true, 0)
        );
    }

    #[tokio::test]
    async fn viewers() {
        let pools = common::migrated_pools().await;
        poison(pools.writer(), "viewers", "viewer_id", POISON).await;
        let mut batch: Vec<ViewerMessage> = (0..TWO_STATEMENTS)
            .map(|i| message(&format!("v{i}"), "name"))
            .collect();
        batch.push(message(POISON, "name"));

        let result = SqliteViewerRepo::new(pools.clone())
            .record_messages(&batch)
            .await;

        assert_eq!(
            (result.is_err(), count(pools.writer(), "viewers").await),
            (true, 0)
        );
    }
}

mod duplicate_row_keeps_stored_copy {
    use super::*;

    #[tokio::test]
    async fn event_log() {
        let pools = common::migrated_pools().await;
        let repo = SqliteEventLogRepo::new(pools.clone());
        let stored = Event::new(EventSource::Core, "original", serde_json::Value::Null);
        repo.insert_batch(&[Arc::new(stored.clone())])
            .await
            .unwrap();
        let mut duplicate = stored.clone();
        duplicate.kind = "overwrite".to_string();
        let fresh = Event::new(EventSource::Core, "fresh", serde_json::Value::Null);

        repo.insert_batch(&[Arc::new(duplicate), Arc::new(fresh)])
            .await
            .unwrap();

        assert_eq!(
            repo.get(stored.id).await.unwrap().map(|event| event.kind),
            Some("original".to_string())
        );
    }

    #[tokio::test]
    async fn chat_history() {
        let pools = common::migrated_pools().await;
        let repo = SqliteChatHistoryRepo::new(pools.clone());
        repo.append_batch(std::slice::from_ref(&chat_row("m1", "original")))
            .await
            .unwrap();

        repo.append_batch(&[chat_row("m1", "overwrite"), chat_row("m2", "fresh")])
            .await
            .unwrap();

        let authors: Vec<String> = repo
            .list_recent(10)
            .await
            .unwrap()
            .into_iter()
            .filter(|row| row.id == "m1")
            .map(|row| row.author)
            .collect();
        assert_eq!(authors, vec!["original".to_string()]);
    }
}

mod viewer_batch {
    use super::*;

    async fn recorded_twice(repo: &SqliteViewerRepo) -> OffsetDateTime {
        repo.record_messages(&[message("v1", "old-name")])
            .await
            .unwrap();
        let first_seen = repo
            .get(PlatformId::Twitch, "v1")
            .await
            .unwrap()
            .unwrap()
            .first_seen_at;
        repo.record_messages(&[
            message("v1", "mid-name"),
            message("v2", "other"),
            message("v1", "new-name"),
        ])
        .await
        .unwrap();
        first_seen
    }

    #[tokio::test]
    async fn takes_last_name_in_batch() {
        let pools = common::migrated_pools().await;
        let repo = SqliteViewerRepo::new(pools.clone());
        recorded_twice(&repo).await;

        let v1 = repo.get(PlatformId::Twitch, "v1").await.unwrap().unwrap();
        assert_eq!(v1.username, "new-name");
    }

    #[tokio::test]
    async fn keeps_first_seen_time() {
        let pools = common::migrated_pools().await;
        let repo = SqliteViewerRepo::new(pools.clone());
        let first_seen = recorded_twice(&repo).await;

        let v1 = repo.get(PlatformId::Twitch, "v1").await.unwrap().unwrap();
        assert_eq!(v1.first_seen_at, first_seen);
    }
}
