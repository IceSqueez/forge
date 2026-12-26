use forge_bus::EventBus;
use forge_engine::{QueueAdmission, QueueSchedulerHandle, SchedulerRequest, WatchedRun};
use forge_events::{Event, EventSource, ManualTestRun, TypedEvent};
use forge_types::{ActionId, ArgStack, QueueId};

use crate::engine_failure::engine_failure;
use forge_ui_base::RepoFailure;

pub(super) fn manual_test_root(action_id: ActionId) -> Event {
    ManualTestRun { action_id }.into_event(EventSource::Core, None)
}

pub(super) struct TestRunRequest {
    pub(crate) root: Event,
    pub(crate) action_id: ActionId,
    pub(crate) queue_id: QueueId,
    pub(crate) admission: QueueAdmission,
    pub(crate) trigger_kind: Option<String>,
    pub(crate) initial_args: ArgStack,
}

pub(super) async fn dispatch_test_run(
    scheduler: &QueueSchedulerHandle,
    bus: &EventBus,
    request: TestRunRequest,
) -> Result<WatchedRun, RepoFailure> {
    let TestRunRequest {
        root,
        action_id,
        queue_id,
        admission,
        trigger_kind,
        initial_args,
    } = request;
    let trigger_event_id = root.id;
    bus.record(root);
    scheduler
        .dispatch_watched(SchedulerRequest {
            queue_id,
            action_id,
            trigger_event_id,
            trigger_kind,
            manual_test: true,
            initial_args,
            admission,
        })
        .map_err(engine_failure)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use forge_engine::{ActionCancelRegistry, Catalog, QueueScheduler, spawn_action_engine};
    use forge_registry::SubActionRegistry;

    use super::*;
    use forge_bus::NullEventLogRepo;
    use forge_host::test_support::{runtime, sandboxed_provider};
    use forge_storage::test_support::seed_action;

    const RUN_SETTLE: Duration = Duration::from_secs(30);

    #[test]
    fn test_run_dispatch_marks_the_finished_run_as_a_manual_test() {
        let rt = runtime();
        let manual_test = rt.block_on(async {
            let provider = sandboxed_provider().await;
            let action_id = seed_action(&provider, "Scene", Vec::new()).await;
            let queue = provider
                .queue_repo()
                .get(forge_types::DEFAULT_QUEUE_ID)
                .await
                .unwrap()
                .expect("migrations seed the default queue");
            let queue_id = queue.id;
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let engine = spawn_action_engine(forge_engine::ActionEngineParts {
                bus: Arc::clone(&bus),
                catalog: Catalog::new(
                    provider.action_repo(),
                    provider.trigger_instance_repo(),
                    provider.catalog_revision(),
                ),
                actions: provider.action_repo(),
                history: provider.history_repo(),
                sub_action_registry: Arc::new(SubActionRegistry::new()),
                cancel_registry: Arc::new(ActionCancelRegistry::new()),
                date_names: forge_bus::DateNamesHandle::default(),
                config: forge_engine::EngineTunables::default(),
            });
            let scheduler = QueueScheduler::spawn(engine, Arc::clone(&bus), vec![queue]);
            let mut sub = bus.subscribe();

            dispatch_test_run(
                &scheduler,
                &bus,
                TestRunRequest {
                    root: manual_test_root(action_id),
                    action_id,
                    queue_id,
                    admission: QueueAdmission::default(),
                    trigger_kind: None,
                    initial_args: ArgStack::new(),
                },
            )
            .await
            .unwrap();

            tokio::time::timeout(RUN_SETTLE, async {
                loop {
                    let event = sub.recv().await.expect("the bus stays open");
                    if event.kind == "action.done" {
                        return event.payload["manual_test"].clone();
                    }
                }
            })
            .await
            .expect("the engine finishes the test run")
        });

        assert_eq!(manual_test, serde_json::Value::Bool(true));
    }
}
