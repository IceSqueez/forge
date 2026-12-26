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
