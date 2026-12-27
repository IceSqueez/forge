#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeMap;

use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use rstest::rstest;
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_ORIGIN: i64 = 81;
const MISSING_EVENT: &str = "evicted-event";

struct SeededDb {
    pool: SqlitePool,
    _dir: TempDir,
}

async fn db_at_previous_schema() -> SeededDb {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = common::database_url(&dir);
    let pool = connect(&url).await.expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_ORIGIN, &pool)
        .await
        .expect("the schema before data origin");
    SeededDb { pool, _dir: dir }
}

async fn insert_event(pool: &SqlitePool, id: &str, source: &str, caused_by: Option<&str>) {
    sqlx::query(
        "INSERT INTO event_log (id, source, kind, timestamp, caused_by)
         VALUES (?, ?, 'chat.message', 0, ?)",
    )
    .bind(id)
    .bind(source)
    .bind(caused_by)
    .execute(pool)
    .await
    .expect("an event row");
}

async fn seed_trigger_events(pool: &SqlitePool) {
    insert_event(pool, "twitch-event", "twitch", None).await;
    insert_event(pool, "core-event", "core", Some("twitch-event")).await;
}

async fn insert_action_run(pool: &SqlitePool, action_id: &str, trigger: Option<&str>) {
    sqlx::query(
        "INSERT INTO action_history
            (action_id, triggering_event_id, started_at, duration_ms, outcome, context)
         VALUES (?, ?, 0, 0, 'success', '{}')",
    )
    .bind(action_id)
    .bind(trigger)
    .execute(pool)
    .await
    .expect("an action run");
}

async fn insert_scheduled_run(pool: &SqlitePool, label: &str, trigger: Option<&str>) {
    sqlx::query(
        "INSERT INTO scheduled_runs
            (target_action_id, due_at, missed_policy, args, trigger_event_id, scheduled_at, label)
         VALUES ('action', 0, 'run_late_once', '{}', ?, 0, ?)",
    )
    .bind(trigger)
    .bind(label)
    .execute(pool)
    .await
    .expect("a scheduled run");
}

async fn origins(pool: &SqlitePool, sql: &'static str) -> BTreeMap<String, String> {
    sqlx::query_as::<_, (String, String)>(sql)
        .fetch_all(pool)
        .await
        .expect("origin rows")
        .into_iter()
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum RunTable {
    ActionHistory,
    ScheduledRuns,
}

impl RunTable {
    async fn insert(self, pool: &SqlitePool, key: &str, trigger: Option<&str>) {
        match self {
            Self::ActionHistory => insert_action_run(pool, key, trigger).await,
            Self::ScheduledRuns => insert_scheduled_run(pool, key, trigger).await,
        }
    }

    async fn origin(self, pool: &SqlitePool, key: &str) -> Option<String> {
        let sql = match self {
            Self::ActionHistory => "SELECT action_id, data_origin FROM action_history",
            Self::ScheduledRuns => "SELECT label, data_origin FROM scheduled_runs",
        };
        origins(pool, sql).await.remove(key)
    }
}

#[rstest]
#[case::twitch("twitch", None, "twitch")]
#[case::youtube("youtube", None, "youtube")]
#[case::kick("kick", None, "kick")]
#[case::obs("obs", None, "unattributed")]
#[case::core("core", None, "unattributed")]
#[case::core_caused_by_twitch("core", Some("cause"), "unattributed")]
#[tokio::test]
async fn labels_event_by_platform_source(
    #[case] source: &str,
    #[case] caused_by: Option<&str>,
    #[case] origin: &str,
) {
    let db = db_at_previous_schema().await;
    insert_event(&db.pool, "cause", "twitch", None).await;
    insert_event(&db.pool, "event", source, caused_by).await;

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(
        origins(&db.pool, "SELECT id, data_origin FROM event_log")
            .await
            .remove("event"),
        Some(origin.to_owned())
    );
}

#[rstest]
#[case::untriggered(None, "local")]
#[case::from_platform_event(Some("twitch-event"), "twitch")]
#[case::from_core_event(Some("core-event"), "unattributed")]
#[case::from_missing_event(Some(MISSING_EVENT), "unattributed")]
#[tokio::test]
async fn labels_run_by_trigger_event(
    #[values(RunTable::ActionHistory, RunTable::ScheduledRuns)] table: RunTable,
    #[case] trigger: Option<&str>,
    #[case] origin: &str,
) {
    let db = db_at_previous_schema().await;
    seed_trigger_events(&db.pool).await;
    table.insert(&db.pool, "run", trigger).await;

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(table.origin(&db.pool, "run").await, Some(origin.to_owned()));
}
