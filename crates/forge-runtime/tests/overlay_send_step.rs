use crate::common;

use std::sync::Arc;

use forge_bus::{EventBus, EventBusConfig, NullEventLogRepo};
use forge_events::test_support::NullPublisher;
use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};
use forge_registry::{OVERLAY_OPTIONS_KEY, RunContext, StepCardDetail};
use forge_runtime::FrozenRuntime;
use forge_types::{ArgStack, EventId, SubActionConfig, SubActionOutcome, Variant};
use tempfile::TempDir;

fn config(pairs: &[(&str, Variant)]) -> SubActionConfig {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

async fn frozen_core_runtime() -> (FrozenRuntime, TempDir) {
    let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
        .await
        .into_parts();
    let bus = EventBus::new(Arc::new(NullEventLogRepo), EventBusConfig::default());
    let parts = common::wiring_parts(Arc::new(backend), bus).await;
    (common::frozen_runtime(parts).await, media)
}

#[tokio::test]
async fn a_step_that_cannot_reach_an_overlay_fails_rather_than_reporting_success() {
    let (runtime, _backend) = frozen_core_runtime().await;
    let runner = runtime
        .sub_action_registry
        .get(OVERLAY_SEND_KIND_ID)
        .unwrap();
    let stack = ArgStack::new();

    for (cfg, label) in [
        (
            SubActionConfig::new(),
            "a step saved before an overlay was picked",
        ),
        (
            config(&[(OVERLAY_TARGET_KEY, Variant::String(String::new()))]),
            "an overlay selection cleared back to nothing",
        ),
        (
            config(&[(OVERLAY_TARGET_KEY, Variant::String("   ".to_owned()))]),
            "an overlay selection holding only blank space",
        ),
        (
            config(&[(OVERLAY_TARGET_KEY, Variant::String("goal-box".to_owned()))]),
            "an overlay that is not stored",
        ),
    ] {
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

        let (telemetry, _) = runner.execute(&cfg, &ctx).await;

        assert!(
            matches!(telemetry.outcome, SubActionOutcome::Failed(_)),
            "{label} produced {:?}, so the run history shows a delivery that never happened",
            telemetry.outcome
        );
    }
}

#[tokio::test]
async fn a_step_card_names_the_overlay_the_step_sends_to() {
    let (runtime, _backend) = frozen_core_runtime().await;
    let runner = runtime
        .sub_action_registry
        .get(OVERLAY_SEND_KIND_ID)
        .unwrap();

    for (cfg, expected) in [
        (
            config(&[(OVERLAY_TARGET_KEY, Variant::String("chat-b".to_owned()))]),
            "chat-b",
        ),
        (SubActionConfig::new(), ""),
    ] {
        assert_eq!(
            runner.card_detail(&cfg),
            Some(StepCardDetail::OptionLabel {
                options_key: OVERLAY_OPTIONS_KEY,
                value: expected.to_owned(),
            }),
            "{cfg:?}"
        );
    }
}
