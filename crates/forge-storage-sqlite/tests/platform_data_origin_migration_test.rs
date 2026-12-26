#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeMap;

use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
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

fn expected(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, origin)| ((*key).to_owned(), (*origin).to_owned()))
        .collect()
}

#[tokio::test]
async fn backfill_labels_platform_sourced_events_with_their_platform_and_the_rest_unattributed() {
    let db = db_at_previous_schema().await;
    for (id, source) in [
        ("twitch", "twitch"),
        ("youtube", "youtube"),
        ("kick", "kick"),
        ("obs", "obs"),
        ("core", "core"),
    ] {
        insert_event(&db.pool, id, source, None).await;
    }
    insert_event(&db.pool, "core-caused-by-twitch", "core", Some("twitch")).await;

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(
        origins(&db.pool, "SELECT id, data_origin FROM event_log").await,
        expected(&[
            ("twitch", "twitch"),
            ("youtube", "youtube"),
            ("kick", "kick"),
            ("obs", "unattributed"),
            ("core", "unattributed"),
            ("core-caused-by-twitch", "unattributed"),
        ])
    );
}

#[tokio::test]
async fn backfill_labels_action_runs_local_without_a_trigger_and_otherwise_by_the_trigger_event() {
    let db = db_at_previous_schema().await;
    seed_trigger_events(&db.pool).await;
    for (action_id, trigger) in [
        ("quick", None),
        ("from-twitch", Some("twitch-event")),
        ("from-core", Some("core-event")),
        ("from-missing", Some(MISSING_EVENT)),
    ] {
        insert_action_run(&db.pool, action_id, trigger).await;
    }

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(
        origins(
            &db.pool,
            "SELECT action_id, data_origin FROM action_history"
        )
        .await,
        expected(&[
            ("quick", "local"),
            ("from-twitch", "twitch"),
            ("from-core", "unattributed"),
            ("from-missing", "unattributed"),
        ])
    );
}

#[tokio::test]
async fn backfill_labels_scheduled_runs_local_without_a_trigger_and_otherwise_by_the_trigger_event()
{
    let db = db_at_previous_schema().await;
    seed_trigger_events(&db.pool).await;
    for (label, trigger) in [
        ("untriggered", None),
        ("from-twitch", Some("twitch-event")),
        ("from-core", Some("core-event")),
        ("from-missing", Some(MISSING_EVENT)),
    ] {
        insert_scheduled_run(&db.pool, label, trigger).await;
    }

    apply_migrations(&db.pool).await.expect("migrate");

    assert_eq!(
        origins(&db.pool, "SELECT label, data_origin FROM scheduled_runs").await,
        expected(&[
            ("untriggered", "local"),
            ("from-twitch", "twitch"),
            ("from-core", "unattributed"),
            ("from-missing", "unattributed"),
        ])
    );
}
