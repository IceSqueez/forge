#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::TEST_KEY;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use forge_events::{Event, EventSource};
use forge_storage::{
    DataProvider, ExecutionStatus, MissedRunPolicy, ScheduledRunId, ScheduledRunOutcome,
    ScheduledRunSpec, ScriptRepo, set_action_history_retention_days, set_event_log_retention_days,
};
use forge_storage_sqlite::{OpenConfig, SqliteBackend};
use forge_types::{
    ActionId, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome, ScriptId,
};
use rstest::rstest;
use sqlx::SqlitePool;
use sqlx::sqlite::SqlitePoolOptions;
use time::OffsetDateTime;

const RUN_DURATION_MS: u64 = 5;
const CADENCE: Duration = Duration::from_millis(50);
const HANG_GUARD: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(5);
const CHUNK_ROWS: usize = 1_000;
fn default_window() -> time::Duration {
    time::Duration::days(i64::from(forge_storage::DEFAULT_EVENT_LOG_RETENTION_DAYS))
}

fn just_past_the_default_window() -> time::Duration {
    default_window() + time::Duration::days(1)
}

const BEYOND_ANY_WINDOW: time::Duration = time::Duration::days(3_650);

struct Db {
    backend: SqliteBackend,
    side: SqlitePool,
    url: String,
    dir: tempfile::TempDir,
}

async fn open() -> Db {
    let dir = tempfile::tempdir().expect("create tmpdir");
    let url = format!("sqlite:{}", dir.path().join("test.db").display());
    open_at(dir, url).await
}

async fn open_at(dir: tempfile::TempDir, url: String) -> Db {
    let backend = SqliteBackend::open(OpenConfig {
        prune_interval: CADENCE,
        ..OpenConfig::fixed_key(&url, TEST_KEY, dir.path().join("media"))
    })
    .await
    .expect("open");
    let side = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("side connection");
    Db {
        backend,
        side,
        url,
        dir,
    }
}

async fn within_hang_guard<T>(work: impl Future<Output = T>) -> Option<T> {
    tokio::time::timeout(HANG_GUARD, work).await.ok()
}

fn aged(age: time::Duration) -> Arc<Event> {
    Arc::new(Event {
        id: EventId::new(),
        source: EventSource::Twitch,
        kind: "twitch.channel.chat.message".to_owned(),
        timestamp: OffsetDateTime::now_utc() - age,
        payload: serde_json::Value::Null,
        caused_by: None,
        replay: false,
        causation_depth: 0,
        severity: Default::default(),
        data_origin: forge_types::DataOrigin::Unattributed,
    })
}

fn aged_batch(n: usize, age: time::Duration) -> Vec<Arc<Event>> {
    (0..n).map(|_| aged(age)).collect()
}

fn spec(due_at: OffsetDateTime, scheduled_at: OffsetDateTime, label: &str) -> ScheduledRunSpec {
    ScheduledRunSpec {
        target_action_id: ActionId::new(),
        due_at,
        key: None,
        missed_run_policy: MissedRunPolicy::RunLateOnce,
        args: Default::default(),
        scheduled_by_action: None,
        scheduled_by_run: None,
        trigger_event_id: None,
        replay: false,
        scheduled_at,
        label: label.to_owned(),
        data_origin: forge_types::DataOrigin::Local,
    }
}

impl Db {
    async fn restarted(self) -> Db {
        let Db {
            backend,
            side,
            url,
            dir,
        } = self;
        backend.shutdown().await;
        drop(backend);
        side.close().await;
        open_at(dir, url).await
    }

    async fn store(&self, events: &[Arc<Event>]) {
        self.backend
            .event_log_repo()
            .insert_batch(events)
            .await
            .expect("insert");
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
            .fetch_one(&self.side)
            .await
            .unwrap()
    }

    async fn reaches(&self, table: &str, done: impl Fn(i64) -> bool) -> bool {
        within_hang_guard(async {
            while !done(self.count(table).await) {
                tokio::time::sleep(POLL).await;
            }
        })
        .await
        .is_some()
    }

    async fn resolved_run(&self, age: time::Duration) -> ScheduledRunId {
        let repo = self.backend.scheduled_run_repo();
        let resolved_at = OffsetDateTime::now_utc() - age;
        let id = repo
            .schedule(&spec(resolved_at, resolved_at, "follow-up"))
            .await
            .unwrap()
            .id;
        repo.settle(id, ScheduledRunOutcome::Failed, None, resolved_at)
            .await
            .unwrap();
        id
    }

    async fn is_scheduled(&self, id: ScheduledRunId) -> bool {
        self.backend
            .scheduled_run_repo()
            .get(id)
            .await
            .unwrap()
            .is_some()
    }

    async fn after_a_full_sweep(&self) {
        for _ in 0..2 {
            let marker = self.resolved_run(BEYOND_ANY_WINDOW).await;
            let pruned = within_hang_guard(async {
                while self.is_scheduled(marker).await {
                    tokio::time::sleep(POLL).await;
                }
            })
            .await;
            assert!(pruned.is_some(), "the pruner never completed a sweep");
        }
    }

    async fn record_run(&self, age: time::Duration) {
        let started_at = OffsetDateTime::now_utc() - age;
        let action_id = ActionId::new();
        self.backend
            .history_repo()
            .save_batch(std::slice::from_ref(&ExecutionContext {
                action_id,
                metadata: ExecutionMetadata::Trigger {
                    event_id: EventId::new(),
                    trigger_kind: None,
                },
                arg_stack_snapshot: Default::default(),
                started_at,
                completed_at: Some(started_at),
                telemetry: vec![],
                outcome: ExecutionOutcome::Success,
                data_origin: forge_types::DataOrigin::Unattributed,
            }))
            .await
            .expect("save run");
        self.backend
            .action_repo()
            .record_executions(&[forge_storage::ActionExecution {
                action_id,
                started_at,
                duration_ms: RUN_DURATION_MS,
                status: ExecutionStatus::Success,
            }])
            .await
            .expect("record execution");
    }

    async fn record_script_run(&self, age: time::Duration) {
        ScriptRepo::record_execution(
            self.backend.script_repo().as_ref(),
            ScriptId::new(),
            OffsetDateTime::now_utc() - age,
            RUN_DURATION_MS,
            ExecutionStatus::Success,
        )
        .await
        .expect("record script execution");
    }

    async fn contains(&self, id: EventId) -> bool {
        self.backend
            .event_log_repo()
            .get(id)
            .await
            .expect("get")
            .is_some()
    }
}

mod sweep {
    use super::*;

    mod event_log {
        use super::*;

        #[tokio::test]
        async fn deletes_events_older_than_window_across_full_chunks() {
            let db = open().await;
            db.store(&aged_batch(2 * CHUNK_ROWS, just_past_the_default_window()))
                .await;

            db.after_a_full_sweep().await;

            assert_eq!(db.count("event_log").await, 0);
        }

        #[rstest]
        #[case::just_inside_window(default_window() - time::Duration::hours(1))]
        #[case::recent(time::Duration::days(1))]
        #[tokio::test]
        async fn keeps_event_inside_window(#[case] age: time::Duration) {
            let db = open().await;
            let event = aged(age);
            db.store(&[Arc::clone(&event)]).await;

            db.after_a_full_sweep().await;

            assert!(db.contains(event.id).await);
        }
    }

    mod scheduled_runs {
        use super::*;

        #[tokio::test]
        async fn prunes_resolved_run_older_than_window() {
            let db = open().await;
            let expired = db.resolved_run(just_past_the_default_window()).await;

            db.after_a_full_sweep().await;

            assert!(!db.is_scheduled(expired).await);
        }

        #[tokio::test]
        async fn keeps_resolved_run_inside_window() {
            let db = open().await;
            let recent = db.resolved_run(time::Duration::days(1)).await;

            db.after_a_full_sweep().await;

            assert!(db.is_scheduled(recent).await);
        }

        #[tokio::test]
        async fn keeps_overdue_pending_run() {
            let db = open().await;
            let now = OffsetDateTime::now_utc();
            let pending = db
                .backend
                .scheduled_run_repo()
                .schedule(&spec(
                    now - time::Duration::days(30),
                    now - time::Duration::days(31),
                    "overdue",
                ))
                .await
                .unwrap()
                .id;

            db.after_a_full_sweep().await;

            assert!(db.is_scheduled(pending).await);
        }
    }

    #[tokio::test]
    async fn prunes_table_by_own_window() {
        let db = open().await;
        set_event_log_retention_days(db.backend.settings_repo().as_ref(), 3)
            .await
            .unwrap();
        set_action_history_retention_days(db.backend.settings_repo().as_ref(), 30)
            .await
            .unwrap();
        let db = db.restarted().await;
        db.store(&[aged(time::Duration::days(2)), aged(time::Duration::days(4))])
            .await;
        db.resolved_run(time::Duration::days(2)).await;
        db.resolved_run(time::Duration::days(4)).await;
        db.record_run(time::Duration::days(20)).await;
        db.record_run(time::Duration::days(40)).await;
        db.record_script_run(time::Duration::days(20)).await;
        db.record_script_run(time::Duration::days(40)).await;
        let tables = [
            "event_log",
            "scheduled_runs",
            "action_history",
            "action_executions",
            "script_executions",
        ];

        db.after_a_full_sweep().await;

        let mut counts = Vec::new();
        for table in tables {
            counts.push((table, db.count(table).await));
        }
        assert_eq!(counts, tables.map(|table| (table, 1)));
    }
}

mod running_pruner {
    use super::*;

    #[tokio::test]
    async fn applies_shrunk_event_log_window() {
        let db = open().await;
        db.store(&[
            aged(time::Duration::days(30)),
            aged(time::Duration::days(5)),
        ])
        .await;
        db.after_a_full_sweep().await;

        set_event_log_retention_days(db.backend.settings_repo().as_ref(), 3)
            .await
            .unwrap();

        assert!(db.reaches("event_log", |rows| rows == 0).await);
    }

    #[tokio::test]
    async fn applies_shrunk_action_history_window() {
        let db = open().await;
        set_action_history_retention_days(db.backend.settings_repo().as_ref(), 30)
            .await
            .unwrap();
        let db = db.restarted().await;
        db.record_run(time::Duration::days(40)).await;
        db.record_run(time::Duration::days(20)).await;
        db.after_a_full_sweep().await;

        set_action_history_retention_days(db.backend.settings_repo().as_ref(), 10)
            .await
            .unwrap();

        assert!(db.reaches("action_history", |rows| rows == 0).await);
    }

    #[tokio::test]
    async fn stops_when_backend_dropped() {
        let db = open().await;
        db.after_a_full_sweep().await;
        let stopped = db.backend.retention_pruner_stopped();

        drop(db.backend);

        assert!(within_hang_guard(stopped).await.is_some());
    }
}
