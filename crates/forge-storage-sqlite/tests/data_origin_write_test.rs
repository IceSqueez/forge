#![expect(clippy::expect_used, reason = "test fixtures")]
mod common;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use forge_events::{Event, EventSource};
use forge_storage::{DataProvider, MissedRunPolicy, ScheduledRunSpec};
use forge_storage_sqlite::{SqliteBackend, connect};
use forge_types::{ActionId, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome};
use sqlx::SqlitePool;
use tempfile::TempDir;
use time::OffsetDateTime;

use common::{Sandboxed, TEST_KEY, sandboxed_backend_at};

struct Db {
    backend: Sandboxed<SqliteBackend>,
    raw: SqlitePool,
    _dir: TempDir,
}

async fn open() -> Db {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = common::database_url(&dir);
    let backend = sandboxed_backend_at(&url, TEST_KEY).await;
    let raw = connect(&url).await.expect("a raw connection");
    Db {
        backend,
        raw,
        _dir: dir,
    }
}

async fn pairs(pool: &SqlitePool, sql: &'static str) -> BTreeSet<(String, String)> {
    sqlx::query_as::<_, (String, String)>(sql)
        .fetch_all(pool)
        .await
        .expect("origin rows")
        .into_iter()
        .collect()
}

fn expected(items: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    items
        .iter()
        .map(|(key, origin)| ((*key).to_owned(), (*origin).to_owned()))
        .collect()
}

fn event(source: EventSource) -> Event {
    Event {
        id: EventId::new(),
        source,
        kind: "chat.message".to_owned(),
        timestamp: OffsetDateTime::now_utc(),
        payload: serde_json::Value::Null,
        caused_by: None,
        replay: false,
        causation_depth: 0,
    }
}

fn run(metadata: ExecutionMetadata) -> ExecutionContext {
    ExecutionContext {
        action_id: ActionId::new(),
        metadata,
        arg_stack_snapshot: BTreeMap::new(),
        started_at: OffsetDateTime::now_utc(),
        completed_at: Some(OffsetDateTime::now_utc()),
        telemetry: vec![],
        outcome: ExecutionOutcome::Success,
    }
}

fn triggered() -> ExecutionMetadata {
    ExecutionMetadata::Trigger {
        event_id: EventId::new(),
        trigger_kind: None,
    }
}

fn quick_action() -> ExecutionMetadata {
    ExecutionMetadata::QuickAction {
        builtin_id: "obs".to_owned(),
        label: "Start stream".to_owned(),
    }
}

fn scheduled(label: &str, trigger_event_id: Option<EventId>) -> ScheduledRunSpec {
    let now = OffsetDateTime::now_utc();
    ScheduledRunSpec {
        target_action_id: ActionId::new(),
        due_at: now + time::Duration::days(1),
        key: None,
        missed_run_policy: MissedRunPolicy::RunLateOnce,
        args: BTreeMap::new(),
        scheduled_by_action: None,
        scheduled_by_run: None,
        trigger_event_id,
        replay: false,
        scheduled_at: now,
        label: label.to_owned(),
    }
}

#[tokio::test]
async fn stored_events_carry_their_platform_as_origin_and_other_sources_stay_unattributed() {
    let db = open().await;
    let repo = db.backend.event_log_repo();
    for source in [EventSource::Twitch, EventSource::Core] {
        repo.insert(&event(source)).await.expect("insert");
    }
    repo.insert_batch(&[
        Arc::new(event(EventSource::YouTube)),
        Arc::new(event(EventSource::Kick)),
        Arc::new(event(EventSource::Obs)),
    ])
    .await
    .expect("insert batch");

    assert_eq!(
        pairs(&db.raw, "SELECT source, data_origin FROM event_log").await,
        expected(&[
            ("twitch", "twitch"),
            ("core", "unattributed"),
            ("youtube", "youtube"),
            ("kick", "kick"),
            ("obs", "unattributed"),
        ])
    );
}

#[tokio::test]
async fn stored_action_runs_are_local_without_a_trigger_event_and_unattributed_with_one() {
    let db = open().await;
    let repo = db.backend.history_repo();
    repo.save(&run(quick_action())).await.expect("save");
    repo.save(&run(triggered())).await.expect("save");
    repo.save_batch(&[run(quick_action()), run(triggered())])
        .await
        .expect("save batch");

    assert_eq!(
        pairs(
            &db.raw,
            "SELECT CASE WHEN triggering_event_id IS NULL THEN 'none' ELSE 'event' END
                    || '-' || id,
                    data_origin
             FROM action_history"
        )
        .await,
        expected(&[
            ("none-1", "local"),
            ("event-2", "unattributed"),
            ("none-3", "local"),
            ("event-4", "unattributed"),
        ])
    );
}

#[tokio::test]
async fn stored_scheduled_runs_are_local_without_a_trigger_event_and_unattributed_with_one() {
    let db = open().await;
    let repo = db.backend.scheduled_run_repo();
    repo.schedule(&scheduled("untriggered", None))
        .await
        .expect("schedule");
    repo.schedule(&scheduled("triggered", Some(EventId::new())))
        .await
        .expect("schedule");

    assert_eq!(
        pairs(&db.raw, "SELECT label, data_origin FROM scheduled_runs").await,
        expected(&[("untriggered", "local"), ("triggered", "unattributed")])
    );
}
