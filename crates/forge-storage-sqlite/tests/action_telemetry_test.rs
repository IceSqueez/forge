#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{ActionTelemetry, DataProvider, ExecutionStatus};
use forge_storage_sqlite::SqliteBackend;
use forge_storage_sqlite::test_support::action_telemetry_at;
use forge_types::ActionId;

use time::OffsetDateTime;

use crate::common;
use common::{action_named, default_queue_id, setup};

fn at(secs: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(secs).expect("valid unix timestamp")
}

const MIDNIGHT: i64 = 1_772_582_400;
const NOON: i64 = MIDNIGHT + 12 * 3_600;

async fn telemetry_at_noon(backend: &SqliteBackend, id: ActionId) -> ActionTelemetry {
    action_telemetry_at(backend, id, at(NOON), MIDNIGHT)
        .await
        .expect("telemetry")
}

#[tokio::test]
async fn telemetry_returns_defaults_for_action_with_no_executions() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let action = action_named("empty_action", queue_id);
    let action_id = action.id;
    backend.action_repo().save(&action).await.expect("save");

    let telemetry = backend
        .action_repo()
        .telemetry(action_id)
        .await
        .expect("telemetry");

    assert!(telemetry.last_fired_at.is_none());
    assert_eq!(telemetry.runs_today, 0);
    assert_eq!(telemetry.avg_duration_ms, None);
    assert_eq!(telemetry.errors_7d, 0);
}

#[tokio::test]
async fn record_execution_success_reflects_in_telemetry() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let action = action_named("success_action", queue_id);
    let action_id = action.id;
    backend.action_repo().save(&action).await.expect("save");

    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id,
            started_at: at(MIDNIGHT + 5),
            duration_ms: 250,
            status: ExecutionStatus::Success,
        }])
        .await
        .expect("record success");

    let telemetry = telemetry_at_noon(&backend, action_id).await;

    assert_eq!(
        telemetry.runs_today, 1,
        "the success run counts toward today"
    );
    assert_eq!(
        telemetry.last_fired_at.map(|t| t.unix_timestamp()),
        Some(MIDNIGHT + 5),
        "last_fired reflects the recorded started_at",
    );
    assert_eq!(
        telemetry.avg_duration_ms,
        Some(250),
        "avg reflects the recorded duration_ms",
    );
    assert_eq!(
        telemetry.errors_7d, 0,
        "a success must not count as an error"
    );
}

#[tokio::test]
async fn record_execution_error_is_counted_in_errors_7d() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let action = action_named("error_action", queue_id);
    let action_id = action.id;
    backend.action_repo().save(&action).await.expect("save");

    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id,
            started_at: at(NOON),
            duration_ms: 50,
            status: ExecutionStatus::Error,
        }])
        .await
        .expect("record error");

    let telemetry = telemetry_at_noon(&backend, action_id).await;

    assert_eq!(
        telemetry.errors_7d, 1,
        "the error run is counted in errors_7d"
    );
    assert_eq!(telemetry.runs_today, 1, "an error is still a run of today");
}

#[tokio::test]
async fn telemetry_aggregates_multiple_recorded_executions() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let action = action_named("stats_action", queue_id);
    let action_id = action.id;
    backend.action_repo().save(&action).await.expect("save");

    let rows = [
        (at(MIDNIGHT + 10), 100, ExecutionStatus::Success),
        (at(MIDNIGHT + 20), 200, ExecutionStatus::Success),
        (at(MIDNIGHT + 30), 150, ExecutionStatus::Error),
        (
            at(NOON) - time::Duration::days(3),
            300,
            ExecutionStatus::Error,
        ),
        (
            at(NOON) - time::Duration::days(8),
            400,
            ExecutionStatus::Error,
        ),
    ];
    for (started, dur, status) in rows {
        backend
            .action_repo()
            .record_executions(&[forge_storage::ActionExecution {
                action_id,
                started_at: started,
                duration_ms: dur,
                status,
            }])
            .await
            .expect("record");
    }

    let telemetry = telemetry_at_noon(&backend, action_id).await;

    assert_eq!(
        telemetry.runs_today, 3,
        "only the three midnight+N rows are today"
    );
    assert_eq!(telemetry.errors_7d, 2, "errors_7d honors the 7-day window");
    assert_eq!(
        telemetry.avg_duration_ms,
        Some(230),
        "avg over every recorded row"
    );
    assert_eq!(
        telemetry.last_fired_at.map(|t| t.unix_timestamp()),
        Some(MIDNIGHT + 30),
        "last_fired is the max started_at",
    );
}

#[tokio::test]
async fn today_starts_at_local_midnight_to_the_second() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let action = action_named("midnight_action", queue_id);
    let action_id = action.id;
    backend.action_repo().save(&action).await.expect("save");

    for started in [MIDNIGHT - 1, MIDNIGHT] {
        backend
            .action_repo()
            .record_executions(&[forge_storage::ActionExecution {
                action_id,
                started_at: at(started),
                duration_ms: 10,
                status: ExecutionStatus::Success,
            }])
            .await
            .expect("record");
    }

    let telemetry = telemetry_at_noon(&backend, action_id).await;

    assert_eq!(telemetry.runs_today, 1);
}

#[tokio::test]
async fn prune_executions_before_removes_older_rows_and_telemetry_excludes_them() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let action = action_named("prune_action", queue_id);
    let action_id = action.id;
    backend.action_repo().save(&action).await.expect("save");

    let now = OffsetDateTime::now_utc();
    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id,
            started_at: now - time::Duration::days(8),
            duration_ms: 999,
            status: ExecutionStatus::Success,
        }])
        .await
        .expect("record old");
    let recent = at(now.unix_timestamp());
    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id,
            started_at: recent,
            duration_ms: 100,
            status: ExecutionStatus::Success,
        }])
        .await
        .expect("record recent");

    let removed = backend
        .action_repo()
        .prune_executions_before(now - time::Duration::days(7), u32::MAX)
        .await
        .expect("prune");

    assert_eq!(
        removed, 1,
        "only the 8-day-old execution predates the 7-day cutoff"
    );
    let telemetry = backend
        .action_repo()
        .telemetry(action_id)
        .await
        .expect("telemetry");
    assert_eq!(
        telemetry.avg_duration_ms,
        Some(100),
        "the pruned row's 999ms duration no longer contributes to the average",
    );
    assert_eq!(
        telemetry.last_fired_at.map(|t| t.unix_timestamp()),
        Some(recent.unix_timestamp()),
        "last_fired reflects the surviving execution",
    );
}

#[tokio::test]
async fn prune_executions_before_uses_second_precision_at_cutoff_boundary() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let action = action_named("boundary_action", queue_id);
    let action_id = action.id;
    backend.action_repo().save(&action).await.expect("save");

    let base = OffsetDateTime::now_utc().unix_timestamp();
    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id,
            started_at: at(base - 1),
            duration_ms: 1,
            status: ExecutionStatus::Success,
        }])
        .await
        .expect("record before");
    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id,
            started_at: at(base),
            duration_ms: 100,
            status: ExecutionStatus::Success,
        }])
        .await
        .expect("record at cutoff");
    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id,
            started_at: at(base + 1),
            duration_ms: 200,
            status: ExecutionStatus::Success,
        }])
        .await
        .expect("record after");

    let removed = backend
        .action_repo()
        .prune_executions_before(at(base), u32::MAX)
        .await
        .expect("prune");

    assert_eq!(
        removed, 1,
        "only the execution one second before the cutoff is pruned"
    );
    let telemetry = backend
        .action_repo()
        .telemetry(action_id)
        .await
        .expect("telemetry");
    assert_eq!(
        telemetry.avg_duration_ms,
        Some(150),
        "average is over the at-cutoff (100) and after-cutoff (200) survivors only",
    );
    assert_eq!(
        telemetry.last_fired_at.map(|t| t.unix_timestamp()),
        Some(base + 1),
        "the cutoff+1s row survives the strict `<` prune",
    );
}

#[tokio::test]
async fn telemetry_is_scoped_per_action() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let action_a = action_named("action_a", queue_id);
    let action_b = action_named("action_b", queue_id);
    backend.action_repo().save(&action_a).await.expect("save a");
    backend.action_repo().save(&action_b).await.expect("save b");

    let midnight = OffsetDateTime::now_utc()
        .replace_time(time::Time::MIDNIGHT)
        .unix_timestamp();

    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id: action_a.id,
            started_at: at(midnight + 10),
            duration_ms: 50,
            status: ExecutionStatus::Success,
        }])
        .await
        .expect("record a");
    backend
        .action_repo()
        .record_executions(&[forge_storage::ActionExecution {
            action_id: action_b.id,
            started_at: at(midnight + 20),
            duration_ms: 500,
            status: ExecutionStatus::Error,
        }])
        .await
        .expect("record b");

    let tel_a = backend
        .action_repo()
        .telemetry(action_a.id)
        .await
        .expect("telemetry a");
    let tel_b = backend
        .action_repo()
        .telemetry(action_b.id)
        .await
        .expect("telemetry b");

    assert_eq!(tel_a.errors_7d, 0, "a's error count excludes b's error row");
    assert_eq!(
        tel_a.avg_duration_ms,
        Some(50),
        "a's avg excludes b's duration"
    );
    assert_eq!(tel_b.errors_7d, 1, "b's error row is scoped to b");
    assert_eq!(
        tel_b.avg_duration_ms,
        Some(500),
        "b's avg excludes a's duration"
    );
}
