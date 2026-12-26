#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;

use std::sync::Arc;

use forge_events::{Event, EventSeverity, EventSource};
use forge_storage::{DataProvider, EventLogRepo};
use forge_storage_sqlite::{MIGRATIONS, SqliteEventLogRepo, SqlitePools, apply_migrations};

const VERSION_BEFORE_SEVERITY: i64 = 89;
const STORED_MILLIS: i64 = 1_700_000_000_000;

async fn insert_raw_row(pools: &SqlitePools, id: &str, millis: i64, severity: Option<&str>) {
    let query = match severity {
        Some(_) => {
            "INSERT INTO event_log (id, source, kind, timestamp, payload, replay, severity)
             VALUES (?, 'core', 'timer.tick', ?, 'null', 0, ?)"
        }
        None => {
            "INSERT INTO event_log (id, source, kind, timestamp, payload, replay)
             VALUES (?, 'core', 'timer.tick', ?, 'null', 0)"
        }
    };
    let mut statement = sqlx::query(query).bind(id).bind(millis);
    if let Some(label) = severity {
        statement = statement.bind(label);
    }
    statement
        .execute(pools.writer())
        .await
        .expect("a raw event row");
}

#[tokio::test]
async fn every_severity_level_survives_the_event_log_write_and_read() {
    let backend = common::setup().await;
    let levels = [
        EventSeverity::Neutral,
        EventSeverity::Positive,
        EventSeverity::Warning,
        EventSeverity::Failure,
    ];
    let events: Vec<Event> = levels
        .iter()
        .map(|&severity| {
            let mut event = Event::new(EventSource::Obs, "scene.changed", serde_json::Value::Null);
            event.severity = severity;
            event
        })
        .collect();
    let shared: Vec<Arc<Event>> = events.iter().cloned().map(Arc::new).collect();
    backend
        .event_log_repo()
        .insert_batch(&shared)
        .await
        .expect("insert");

    let mut read_back = Vec::new();
    for event in &events {
        let fetched = backend
            .event_log_repo()
            .get(event.id)
            .await
            .expect("get")
            .expect("present");
        read_back.push(fetched.severity);
    }

    assert_eq!(read_back, levels);
}

#[tokio::test]
async fn an_unknown_stored_severity_reads_as_neutral_without_failing_the_history_page() {
    let pools = common::migrated_pools().await;
    insert_raw_row(
        &pools,
        "01ARZ3NDEKTSV4RRFFQ69G5FAV",
        STORED_MILLIS,
        Some("catastrophic"),
    )
    .await;
    insert_raw_row(
        &pools,
        "01ARZ3NDEKTSV4RRFFQ69G5FAW",
        STORED_MILLIS + 1,
        Some("warning"),
    )
    .await;

    let page = SqliteEventLogRepo::new(pools.clone())
        .recent_since(10, None)
        .await
        .expect("the history page reads despite the unknown label");

    let severities: Vec<EventSeverity> = page.iter().map(|event| event.severity).collect();
    assert_eq!(
        severities,
        vec![EventSeverity::Warning, EventSeverity::Neutral]
    );
}

#[tokio::test]
async fn rows_written_before_the_severity_column_existed_read_as_neutral() {
    let pools = common::empty_pools().await;
    MIGRATIONS
        .run_to(VERSION_BEFORE_SEVERITY, pools.writer())
        .await
        .expect("the schema before the severity column");
    insert_raw_row(&pools, "01ARZ3NDEKTSV4RRFFQ69G5FAV", STORED_MILLIS, None).await;
    apply_migrations(pools.writer()).await.expect("migrate");

    let page = SqliteEventLogRepo::new(pools.clone())
        .recent_since(10, None)
        .await
        .expect("recent");

    let severities: Vec<EventSeverity> = page.iter().map(|event| event.severity).collect();
    assert_eq!(severities, vec![EventSeverity::Neutral]);
}
