#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeMap;

use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use forge_types::{
    ActionId, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome, SubActionOutcome,
    SubActionTelemetry,
};
use serde_json::Value;
use sqlx::SqlitePool;
use tempfile::TempDir;
use time::OffsetDateTime;

const VERSION_BEFORE_TELEMETRY_REPAIR: i64 = 86;

type Row = (i64, String, String);

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(seconds).expect("a valid instant")
}

fn step(index: usize) -> SubActionTelemetry {
    SubActionTelemetry {
        position: forge_types::StepPosition::TopLevel(index),
        kind: format!("step.{index}"),
        started_at: at(1_700_000_000),
        duration_ms: 3,
        outcome: SubActionOutcome::Success,
        args_in: BTreeMap::new(),
        produced: BTreeMap::new(),
    }
}

fn two_step_run() -> ExecutionContext {
    ExecutionContext {
        action_id: ActionId::new(),
        metadata: ExecutionMetadata::Trigger {
            event_id: EventId::new(),
            trigger_kind: None,
        },
        arg_stack_snapshot: BTreeMap::new(),
        started_at: at(1_700_000_000),
        completed_at: Some(at(1_700_000_001)),
        telemetry: vec![step(0), step(1)],
        outcome: ExecutionOutcome::Success,
        data_origin: forge_types::DataOrigin::Unattributed,
    }
}

fn context_with_telemetry(run: &ExecutionContext, telemetry: Value) -> String {
    let mut value = serde_json::to_value(run).expect("serializable");
    value["telemetry"] = telemetry;
    value.to_string()
}

fn telemetry_stored_as_text(run: &ExecutionContext) -> String {
    let array = serde_json::to_value(&run.telemetry).expect("serializable");
    context_with_telemetry(run, Value::String(array.to_string()))
}

async fn schema_before_repair() -> (SqlitePool, TempDir) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = common::database_url(&dir);
    let pool = connect(&url).await.expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_TELEMETRY_REPAIR, &pool)
        .await
        .expect("the schema before the telemetry repair");
    (pool, dir)
}

async fn insert_raw(pool: &SqlitePool, context: &str) {
    sqlx::query(
        "INSERT INTO action_history
            (action_id, triggering_event_id, started_at, duration_ms, outcome, context)
         VALUES (?, NULL, 0, 0, 'Success', ?)",
    )
    .bind(ActionId::new().to_string())
    .bind(context)
    .execute(pool)
    .await
    .expect("a history row");
}

async fn rows(pool: &SqlitePool) -> Vec<Row> {
    sqlx::query_as("SELECT id, outcome, context FROM action_history ORDER BY id")
        .fetch_all(pool)
        .await
        .expect("history rows")
}

#[tokio::test]
async fn telemetry_stored_as_json_text_becomes_a_decodable_array() {
    let (pool, _dir) = schema_before_repair().await;
    let original = two_step_run();
    insert_raw(&pool, &telemetry_stored_as_text(&original)).await;

    apply_migrations(&pool).await.expect("migrate");

    let (_, _, context) = rows(&pool).await.remove(0);
    let decoded: ExecutionContext =
        serde_json::from_str(&context).expect("the repaired context decodes");
    assert_eq!(decoded, original);
}

#[tokio::test]
async fn rows_whose_telemetry_is_not_a_text_wrapped_array_stay_byte_identical() {
    let (pool, _dir) = schema_before_repair().await;
    let run = two_step_run();
    let array = serde_json::to_value(&run.telemetry).expect("serializable");
    let untouched = [
        context_with_telemetry(&run, array),
        "{\"telemetry\": [ not json".to_owned(),
        context_with_telemetry(&run, Value::String("not json at all".to_owned())),
        context_with_telemetry(&run, Value::String("{\"a\":1}".to_owned())),
    ];
    for context in &untouched {
        insert_raw(&pool, context).await;
    }
    let before = rows(&pool).await;

    apply_migrations(&pool).await.expect("migrate");

    assert_eq!(rows(&pool).await, before);
}
