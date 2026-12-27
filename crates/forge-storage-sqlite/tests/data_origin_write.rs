#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use forge_events::{Event, EventSource};
use forge_storage::{DataProvider, MissedRunPolicy, ScheduledRunSpec};
use forge_storage_sqlite::{SqliteBackend, connect};
use forge_types::{
    ActionId, DataOrigin, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome,
    PlatformId,
};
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

fn event(source: EventSource, data_origin: DataOrigin) -> Event {
    Event {
        id: EventId::new(),
        source,
        kind: "chat.message".to_owned(),
        timestamp: OffsetDateTime::now_utc(),
        payload: serde_json::Value::Null,
        caused_by: None,
        replay: false,
        causation_depth: 0,
        severity: Default::default(),
        data_origin,
    }
}

fn run(data_origin: DataOrigin) -> ExecutionContext {
    ExecutionContext {
        action_id: ActionId::new(),
        metadata: ExecutionMetadata::Trigger {
            event_id: EventId::new(),
            trigger_kind: None,
        },
        arg_stack_snapshot: BTreeMap::new(),
        started_at: OffsetDateTime::now_utc(),
        completed_at: Some(OffsetDateTime::now_utc()),
        telemetry: vec![],
        outcome: ExecutionOutcome::Success,
        data_origin,
    }
}

fn scheduled(label: &str, data_origin: DataOrigin) -> ScheduledRunSpec {
    let now = OffsetDateTime::now_utc();
    ScheduledRunSpec {
        target_action_id: ActionId::new(),
        due_at: now + time::Duration::days(1),
        key: None,
        missed_run_policy: MissedRunPolicy::RunLateOnce,
        args: BTreeMap::new(),
        scheduled_by_action: None,
        scheduled_by_run: None,
        trigger_event_id: Some(EventId::new()),
        replay: false,
        scheduled_at: now,
        label: label.to_owned(),
        data_origin,
    }
}

async fn stored_event(db: &Db, data_origin: DataOrigin) -> EventId {
    let stored = event(EventSource::Core, data_origin);
    db.backend
        .event_log_repo()
        .insert_batch(&[Arc::new(stored.clone())])
        .await
        .expect("insert");
    stored.id
}

async fn corrupt_origin(db: &Db, statement: &'static str) {
    sqlx::query(statement)
        .execute(&db.raw)
        .await
        .expect("corrupt the origin");
}

mod stores_carried_origin {
    use super::*;

    #[tokio::test]
    async fn event_log_whatever_event_source() {
        let db = open().await;
        let repo = db.backend.event_log_repo();
        repo.insert_batch(&[Arc::new(event(
            EventSource::Twitch,
            DataOrigin::Unattributed,
        ))])
        .await
        .expect("insert");
        repo.insert_batch(&[Arc::new(event(
            EventSource::Core,
            DataOrigin::Platform(PlatformId::Kick),
        ))])
        .await
        .expect("insert");
        repo.insert_batch(&[
            Arc::new(event(EventSource::YouTube, DataOrigin::Local)),
            Arc::new(event(
                EventSource::Obs,
                DataOrigin::Platform(PlatformId::YouTube),
            )),
        ])
        .await
        .expect("insert batch");

        assert_eq!(
            pairs(&db.raw, "SELECT source, data_origin FROM event_log").await,
            expected(&[
                ("twitch", "unattributed"),
                ("core", "kick"),
                ("youtube", "local"),
                ("obs", "youtube"),
            ])
        );
    }

    #[tokio::test]
    async fn action_history() {
        let db = open().await;
        let repo = db.backend.history_repo();
        let single = run(DataOrigin::Platform(PlatformId::Twitch));
        let batch = [run(DataOrigin::Local), run(DataOrigin::Unattributed)];
        repo.save_batch(std::slice::from_ref(&single))
            .await
            .expect("save");
        repo.save_batch(&batch).await.expect("save batch");

        let action = |ctx: &ExecutionContext| ctx.action_id.to_string();
        assert_eq!(
            pairs(&db.raw, "SELECT action_id, data_origin FROM action_history").await,
            expected(&[
                (&action(&single), "twitch"),
                (&action(&batch[0]), "local"),
                (&action(&batch[1]), "unattributed"),
            ])
        );
    }

    #[tokio::test]
    async fn scheduled_runs() {
        let db = open().await;
        let repo = db.backend.scheduled_run_repo();
        for (label, origin) in [
            ("kick", DataOrigin::Platform(PlatformId::Kick)),
            ("local", DataOrigin::Local),
            ("unattributed", DataOrigin::Unattributed),
        ] {
            repo.schedule(&scheduled(label, origin))
                .await
                .expect("schedule");
        }

        assert_eq!(
            pairs(&db.raw, "SELECT label, data_origin FROM scheduled_runs").await,
            expected(&[
                ("kick", "kick"),
                ("local", "local"),
                ("unattributed", "unattributed"),
            ])
        );
    }
}

mod reads_back_stored_origin {
    use super::*;

    #[tokio::test]
    async fn event_log() {
        let db = open().await;
        let id = stored_event(&db, DataOrigin::Platform(PlatformId::YouTube)).await;

        let origin = db
            .backend
            .event_log_repo()
            .get(id)
            .await
            .expect("get")
            .expect("the event")
            .data_origin;

        assert_eq!(origin, DataOrigin::Platform(PlatformId::YouTube));
    }

    #[tokio::test]
    async fn scheduled_runs() {
        let db = open().await;
        db.backend
            .scheduled_run_repo()
            .schedule(&scheduled("run", DataOrigin::Local))
            .await
            .expect("schedule");

        let origins: Vec<DataOrigin> = db
            .backend
            .scheduled_run_repo()
            .list_pending()
            .await
            .expect("pending")
            .into_iter()
            .map(|run| run.spec.data_origin)
            .collect();

        assert_eq!(origins, vec![DataOrigin::Local]);
    }
}

mod fails_to_decode_unknown_origin_label {
    use super::*;

    #[tokio::test]
    async fn event_log() {
        let db = open().await;
        let id = stored_event(&db, DataOrigin::Local).await;
        corrupt_origin(&db, "UPDATE event_log SET data_origin = 'Twitch'").await;

        let read = db.backend.event_log_repo().get(id).await;

        assert!(read.is_err(), "{read:?}");
    }

    #[tokio::test]
    async fn scheduled_runs() {
        let db = open().await;
        let placed = db
            .backend
            .scheduled_run_repo()
            .schedule(&scheduled("run", DataOrigin::Local))
            .await
            .expect("schedule");
        corrupt_origin(&db, "UPDATE scheduled_runs SET data_origin = 'Twitch'").await;

        let read = db.backend.scheduled_run_repo().get(placed.id).await;

        assert!(read.is_err(), "{read:?}");
    }
}
