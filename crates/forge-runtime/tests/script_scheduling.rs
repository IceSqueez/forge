#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use forge_events::test_support::NullPublisher;
use forge_test_support::FixedClock;
use std::collections::BTreeMap;
use std::sync::Arc;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::CatchUpSettle;
use forge_registry::{RunContext, SubActionRegistry};
use forge_runtime::RuntimeWiringParts;
use forge_storage::{DataProvider, ScheduledRun};
use forge_storage_sqlite::SqliteBackend;
use forge_types::{ActionId, ArgStack, EventId, Queue, QueueId, SubActionOutcome, Variant};
use tempfile::TempDir;

const RAID_KEY: &str = "raid-thanks";
const INLINE_SCRIPT_KIND_ID: &str = "script.run.inline";

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

struct Harness {
    backend: Arc<SqliteBackend>,
    _media: TempDir,
    queue_id: QueueId,
    steps: Arc<SubActionRegistry>,
}

impl Harness {
    async fn new() -> Self {
        let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
            .await
            .into_parts();
        let backend = Arc::new(backend);
        forge_storage::write_setting(
            backend.settings_repo().as_ref(),
            &forge_script::settings::TIMEOUT_MS,
            &10_000,
        )
        .await
        .unwrap();
        let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;
        let queue = Queue {
            id: QueueId::new(),
            name: "scheduled".to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::new(8).unwrap(),
        };
        dp.queue_repo().save(&queue).await.unwrap();
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let runtime = common::frozen_runtime(RuntimeWiringParts {
            paths: forge_paths::AppPaths::at(std::env::temp_dir().join("forge-tests")),
            config: forge_engine::EngineTunables::default(),
            date_names: forge_bus::DateNamesHandle::default(),
            clock: Arc::new(FixedClock),
            ..common::wiring_parts(dp, bus).await
        })
        .await;
        runtime
            .scheduled_runs_worker
            .start(CatchUpSettle::immediately());
        Self {
            backend,
            _media: media,
            queue_id: queue.id,
            steps: runtime.sub_action_registry,
        }
    }

    async fn action_named(&self, name: &str) -> ActionId {
        let action =
            forge_test_support::sequential_action(ActionId::new(), name, self.queue_id, Vec::new());
        self.backend.action_repo().save(&action).await.unwrap();
        action.id
    }

    async fn pending(&self) -> Vec<ScheduledRun> {
        self.backend
            .scheduled_run_repo()
            .list_pending()
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn inline_script_step_schedules_with_its_run_as_cause() {
    let harness = Harness::new().await;
    let greet = harness.action_named("Greet").await;
    let runner = harness.steps.get(INLINE_SCRIPT_KIND_ID).unwrap();
    let mut config = runner.default_config();
    config.insert(
        "body".to_owned(),
        text(r#"forge::schedule::after("Greet", 3600, #{key: "raid-thanks"});"#),
    );
    let stack = ArgStack::new().set("user".to_owned(), text("ice"));
    let cause = EventId::new();
    let ctx = RunContext::leaf(&stack, 0, cause, &NullPublisher);

    let (telemetry, _) = runner.execute(&config, &ctx).await;

    assert!(
        matches!(telemetry.outcome, SubActionOutcome::Success),
        "{:?}",
        telemetry.outcome
    );
    let spec = harness.pending().await.remove(0).spec;
    assert_eq!(
        (
            spec.target_action_id,
            spec.key,
            spec.trigger_event_id,
            spec.args
        ),
        (
            greet,
            Some(RAID_KEY.to_owned()),
            Some(cause),
            BTreeMap::from([("user".to_owned(), text("ice"))])
        )
    );
}
