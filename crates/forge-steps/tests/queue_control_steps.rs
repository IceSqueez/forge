#![expect(clippy::unwrap_used, reason = "test fixtures")]
use forge_engine::QueueMode;
use forge_events::test_support::NullPublisher;
use forge_registry::{RunContext, SubActionRunner};
use forge_test_support::{code_of, detail_of, failure_message};
use forge_types::{ArgStack, EventId, QueueId, SubActionConfig, SubActionOutcome, Variant};
use rstest::rstest;

use crate::core_steps_rig::{CoreStepsRig, HANG_GUARD, queue};

const PAUSE: &str = "core.queue.pause";
const RESUME: &str = "core.queue.resume";
const CLEAR: &str = "core.queue.clear";

async fn rig_with_queue() -> (CoreStepsRig, QueueId) {
    let queue_id = QueueId::new();
    (
        CoreStepsRig::start(vec![queue(queue_id, 8)]).await,
        queue_id,
    )
}

fn queue_config(queue_id: &str) -> SubActionConfig {
    SubActionConfig::from([("queue_id".to_owned(), Variant::String(queue_id.to_owned()))])
}

async fn run(runner: &dyn SubActionRunner, queue_id: &str) -> SubActionOutcome {
    let stack = ArgStack::new();
    let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
    runner
        .execute(&queue_config(queue_id), &ctx)
        .await
        .0
        .outcome
}

async fn mode_of(rig: &CoreStepsRig, queue_id: QueueId) -> Option<QueueMode> {
    rig.queues
        .queue_states()
        .await
        .unwrap()
        .get(&queue_id)
        .map(|state| state.mode)
}

mod pause {
    use super::*;

    #[tokio::test]
    async fn sets_queue_paused() {
        let (rig, queue_id) = rig_with_queue().await;

        let outcome = run(rig.step(PAUSE), &queue_id.to_string()).await;

        assert_eq!(
            (outcome, mode_of(&rig, queue_id).await),
            (SubActionOutcome::Success, Some(QueueMode::PAUSED))
        );
    }
}

mod resume {
    use super::*;

    #[tokio::test]
    async fn returns_paused_queue_to_running() {
        let (rig, queue_id) = rig_with_queue().await;
        rig.queues
            .set_mode(queue_id, QueueMode::PAUSED)
            .await
            .unwrap();

        let outcome = run(rig.step(RESUME), &queue_id.to_string()).await;

        assert_eq!(
            (outcome, mode_of(&rig, queue_id).await),
            (SubActionOutcome::Success, Some(QueueMode::RUNNING))
        );
    }
}

mod clear {
    use super::*;

    #[tokio::test]
    async fn publishes_queue_cleared_for_its_queue() {
        let (rig, queue_id) = rig_with_queue().await;
        let mut events = rig.bus.subscribe();
        let target = queue_id.to_string();

        let outcome = run(rig.step(CLEAR), &target).await;

        let cleared = tokio::time::timeout(HANG_GUARD, async {
            loop {
                let event = events.recv().await.unwrap();
                if event.kind == "queue.cleared"
                    && event.payload.get("queue_id").and_then(|v| v.as_str())
                        == Some(target.as_str())
                {
                    return;
                }
            }
        })
        .await;
        assert_eq!(
            (outcome, cleared.is_ok()),
            (SubActionOutcome::Success, true)
        );
    }
}

mod queue_id {
    use super::*;

    #[tokio::test]
    async fn fails_naming_field_when_id_is_unparseable() {
        let (rig, _) = rig_with_queue().await;

        let outcome = run(rig.step(PAUSE), "not-a-queue-id").await;

        assert!(
            matches!(&outcome, SubActionOutcome::Failed(m) if forge_test_support::is_field_problem(m, "queue_id", "config.unknown_entry")),
            "{outcome:?}"
        );
    }

    #[rstest]
    #[case::pause(PAUSE)]
    #[case::resume(RESUME)]
    #[case::clear(CLEAR)]
    #[tokio::test]
    async fn fails_with_scheduler_not_found_when_queue_is_unregistered(#[case] kind_id: &str) {
        let (rig, _) = rig_with_queue().await;

        let outcome = run(rig.step(kind_id), &QueueId::new().to_string()).await;

        let refusal = failure_message(&outcome);
        assert_eq!(
            (
                code_of(refusal),
                detail_of(refusal).is_some_and(|d| d.contains("queue not found"))
            ),
            ("core.scheduler_failed".to_owned(), true)
        );
    }
}
