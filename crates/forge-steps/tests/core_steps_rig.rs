#![expect(clippy::unwrap_used, reason = "test fixtures")]
use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{
    ActionCancelRegistry, ActionEngineHandle, Catalog, CatchUpSettle, EngineTunables,
    FrozenTriggers, QueueScheduler, QueueSchedulerHandle, ScheduledRunsHandle,
    ScheduledRunsStartParts, ScriptApiDeps, ScriptCatalog, register_core_triggers,
    reserve_scheduled_runs, spawn_action_engine,
};
use forge_events::{EventPublisher, EventSubscription};
use forge_registry::{OsPorts, SubActionRegistry, SubActionRunner, TriggerRegistry};
use forge_steps::{
    CoreSubActionDeps, register_core_sub_actions, register_scheduled_run_sub_actions,
};
use forge_storage::DataProvider;
use forge_types::{ActionId, Queue, QueueId, SystemWallClock, WallClock};
use tempfile::TempDir;

pub(crate) const HANG_GUARD: Duration = Duration::from_secs(30);

pub(crate) struct CoreStepsRig {
    pub dp: Arc<dyn DataProvider>,
    pub bus: Arc<EventBus>,
    pub steps: Arc<SubActionRegistry>,
    pub engine: ActionEngineHandle,
    pub queues: QueueSchedulerHandle,
    pub scheduled_runs: ScheduledRunsHandle,
    _media: TempDir,
}

pub(crate) fn queue(id: QueueId, concurrency: u32) -> Queue {
    Queue {
        id,
        name: "rig".to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::new(concurrency).unwrap(),
    }
}

impl CoreStepsRig {
    pub(crate) async fn start(queues: Vec<Queue>) -> Self {
        Self::start_with_clock(queues, Arc::new(SystemWallClock)).await
    }

    pub(crate) async fn start_with_clock(queues: Vec<Queue>, clock: Arc<dyn WallClock>) -> Self {
        let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
            .await
            .into_parts();
        let dp: Arc<dyn DataProvider> = Arc::new(backend);
        for queue in &queues {
            dp.queue_repo().save(queue).await.unwrap();
        }
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let (queue_handle, queue_start) = QueueScheduler::reserve();
        let (scheduled_runs, scheduled_start) =
            reserve_scheduled_runs(dp.scheduled_run_repo(), clock);
        let trigger_kinds = FrozenTriggers::default();
        let cancel_registry = Arc::new(ActionCancelRegistry::new());
        let config = EngineTunables::default();

        let mut steps = SubActionRegistry::new();
        register_core_sub_actions(
            &mut steps,
            CoreSubActionDeps {
                globals: dp.globals_repo(),
                user_globals: dp.user_globals_repo(),
                scripts: Arc::new(ScriptCatalog::new(ScriptApiDeps::default())),
                publisher: Arc::clone(&bus) as Arc<dyn EventPublisher>,
                settings: dp.settings_repo(),
                scheduler: queue_handle.clone(),
                trigger_instances: dp.trigger_instance_repo(),
                trigger_kinds: trigger_kinds.clone(),
                actions: dp.action_repo(),
                script_repo: dp.script_repo(),
                cancel_registry: Arc::clone(&cancel_registry),
                config: config.clone(),
                assets_root: media.path().join("assets"),
                os: OsPorts::unavailable(),
            },
        )
        .unwrap();
        register_scheduled_run_sub_actions(&mut steps, scheduled_runs.clone()).unwrap();
        let steps = Arc::new(steps);

        let mut triggers = TriggerRegistry::new();
        register_core_triggers(&mut triggers).unwrap();
        trigger_kinds.freeze(Arc::new(triggers));

        let catalog = Catalog::new(
            dp.action_repo(),
            dp.trigger_instance_repo(),
            dp.catalog_revision(),
        );
        let engine = spawn_action_engine(forge_engine::ActionEngineParts {
            bus: Arc::clone(&bus),
            catalog: Arc::clone(&catalog),
            actions: dp.action_repo(),
            history: dp.history_repo(),
            sub_action_registry: Arc::clone(&steps),
            cancel_registry,
            date_names: forge_bus::DateNamesHandle::default(),
            config,
        });
        queue_start.start(engine.clone(), Arc::clone(&bus), queues);
        scheduled_start.start(ScheduledRunsStartParts {
            revision: dp.scheduled_run_revision(),
            catalog,
            actions: dp.action_repo(),
            queues: queue_handle.clone(),
            bus: Arc::clone(&bus),
            catch_up: CatchUpSettle::immediately(),
        });

        Self {
            dp,
            bus,
            steps,
            engine,
            queues: queue_handle,
            scheduled_runs,
            _media: media,
        }
    }

    pub(crate) fn step(&self, kind_id: &str) -> &dyn SubActionRunner {
        self.steps.get(kind_id).unwrap()
    }
}

pub(crate) async fn action_done(sub: &mut EventSubscription, action_id: ActionId) -> bool {
    let target = action_id.to_string();
    tokio::time::timeout(HANG_GUARD, async {
        loop {
            match sub.recv().await {
                Ok(event)
                    if event.kind == "action.done"
                        && event.payload.get("action_id").and_then(|v| v.as_str())
                            == Some(target.as_str()) =>
                {
                    return true;
                }
                Ok(_) | Err(forge_events::EventsError::LaggingReceiver) => {}
                Err(_) => return false,
            }
        }
    })
    .await
    .unwrap_or(false)
}
