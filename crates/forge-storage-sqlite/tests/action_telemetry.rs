#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{ActionExecution, ActionTelemetry, DataProvider, ExecutionStatus};
use forge_storage_sqlite::SqliteBackend;
use forge_storage_sqlite::test_support::action_telemetry_at;
use forge_types::ActionId;

use time::{Duration, OffsetDateTime};

use crate::common;
use common::{insert_action, setup};

const MIDNIGHT: i64 = 1_772_582_400;
const NOON: i64 = MIDNIGHT + 12 * 3_600;

fn at(secs: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(secs).expect("valid unix timestamp")
}

async fn telemetry_at_noon(backend: &SqliteBackend, id: ActionId) -> ActionTelemetry {
    action_telemetry_at(backend, id, at(NOON), MIDNIGHT)
        .await
        .expect("telemetry")
}

async fn record(
    backend: &SqliteBackend,
    action_id: ActionId,
    started_at: OffsetDateTime,
    duration_ms: u64,
    status: ExecutionStatus,
) {
    backend
        .action_repo()
        .record_executions(&[ActionExecution {
            action_id,
            started_at,
            duration_ms,
            status,
        }])
        .await
        .expect("record execution");
}

mod telemetry {
    use super::*;

    async fn action_with_mixed_history(backend: &SqliteBackend) -> ActionId {
        let id = insert_action(backend, "stats_action").await;
        record(
            backend,
            id,
            at(MIDNIGHT + 10),
            100,
            ExecutionStatus::Success,
        )
        .await;
        record(
            backend,
            id,
            at(MIDNIGHT + 20),
            200,
            ExecutionStatus::Success,
        )
        .await;
        record(backend, id, at(MIDNIGHT + 30), 150, ExecutionStatus::Error).await;
        record(
            backend,
            id,
            at(NOON) - Duration::days(3),
            300,
            ExecutionStatus::Error,
        )
        .await;
        record(
            backend,
            id,
            at(NOON) - Duration::days(8),
            400,
            ExecutionStatus::Error,
        )
        .await;
        id
    }

    #[tokio::test]
    async fn is_empty_when_action_never_ran() {
        let backend = setup().await;
        let id = insert_action(&backend, "empty_action").await;

        assert_eq!(
            telemetry_at_noon(&backend, id).await,
            ActionTelemetry::default()
        );
    }

    #[tokio::test]
    async fn counts_runs_since_local_midnight() {
        let backend = setup().await;
        let id = action_with_mixed_history(&backend).await;

        assert_eq!(telemetry_at_noon(&backend, id).await.runs_today, 3);
    }

    #[tokio::test]
    async fn counts_errors_within_seven_days() {
        let backend = setup().await;
        let id = action_with_mixed_history(&backend).await;

        assert_eq!(telemetry_at_noon(&backend, id).await.errors_7d, 2);
    }

    #[tokio::test]
    async fn averages_every_recorded_duration() {
        let backend = setup().await;
        let id = action_with_mixed_history(&backend).await;

        assert_eq!(
            telemetry_at_noon(&backend, id).await.avg_duration_ms,
            Some(230)
        );
    }

    #[tokio::test]
    async fn reports_latest_start_as_last_fired() {
        let backend = setup().await;
        let id = action_with_mixed_history(&backend).await;

        assert_eq!(
            telemetry_at_noon(&backend, id).await.last_fired_at,
            Some(at(MIDNIGHT + 30))
        );
    }

    #[tokio::test]
    async fn excludes_run_one_second_before_midnight_from_today() {
        let backend = setup().await;
        let id = insert_action(&backend, "midnight_action").await;
        record(&backend, id, at(MIDNIGHT - 1), 10, ExecutionStatus::Success).await;
        record(&backend, id, at(MIDNIGHT), 10, ExecutionStatus::Success).await;

        assert_eq!(telemetry_at_noon(&backend, id).await.runs_today, 1);
    }

    #[tokio::test]
    async fn excludes_other_actions_runs() {
        let backend = setup().await;
        let own = insert_action(&backend, "action_a").await;
        let other = insert_action(&backend, "action_b").await;
        record(
            &backend,
            own,
            at(MIDNIGHT + 10),
            50,
            ExecutionStatus::Success,
        )
        .await;
        record(
            &backend,
            other,
            at(MIDNIGHT + 20),
            500,
            ExecutionStatus::Error,
        )
        .await;

        let telemetry = telemetry_at_noon(&backend, own).await;

        assert_eq!(
            (
                telemetry.runs_today,
                telemetry.errors_7d,
                telemetry.avg_duration_ms
            ),
            (1, 0, Some(50))
        );
    }
}

mod prune_executions_before {
    use super::*;

    const CUTOFF: i64 = NOON;

    async fn action_around_cutoff(backend: &SqliteBackend) -> ActionId {
        let id = insert_action(backend, "boundary_action").await;
        record(backend, id, at(CUTOFF - 1), 1, ExecutionStatus::Success).await;
        record(backend, id, at(CUTOFF), 100, ExecutionStatus::Success).await;
        record(backend, id, at(CUTOFF + 1), 200, ExecutionStatus::Success).await;
        id
    }

    async fn prune(backend: &SqliteBackend) -> u64 {
        backend
            .action_repo()
            .prune_executions_before(at(CUTOFF), u32::MAX)
            .await
            .expect("prune")
    }

    #[tokio::test]
    async fn removes_only_runs_before_cutoff_second() {
        let backend = setup().await;
        action_around_cutoff(&backend).await;

        assert_eq!(prune(&backend).await, 1);
    }

    #[tokio::test]
    async fn drops_pruned_runs_from_telemetry_average() {
        let backend = setup().await;
        let id = action_around_cutoff(&backend).await;
        prune(&backend).await;

        assert_eq!(
            telemetry_at_noon(&backend, id).await.avg_duration_ms,
            Some(150)
        );
    }
}
