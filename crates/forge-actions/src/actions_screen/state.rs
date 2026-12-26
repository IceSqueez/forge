use super::{ActionFormHost, HistoryModalHost, PackExportHost};
use forge_bus::EventBus;
use forge_engine::{ActionsService, QueueSchedulerHandle};
use forge_registry::{SubActionRegistry, TriggerRegistry};
use forge_soundboard::ClipLibrary;
use forge_speak_queue::SpeakQueueHandle;
use forge_storage::{
    ActionRepo, GlobalsRepo, OverlayRepo, QueueRepo, ScriptRepo, TriggerInstanceRepo,
};
use std::sync::Arc;

pub struct ActionsDeps {
    pub action_repo: Arc<dyn ActionRepo>,
    pub queue_repo: Arc<dyn QueueRepo>,
    pub actions_service: Arc<ActionsService>,
    pub trigger_instance_repo: Arc<dyn TriggerInstanceRepo>,
    pub script_repo: Arc<dyn ScriptRepo>,
    pub clip_library: Arc<ClipLibrary>,
    pub globals_repo: Arc<dyn GlobalsRepo>,
    pub overlay_repo: Arc<dyn OverlayRepo>,
    pub speak: Option<SpeakQueueHandle>,
    pub sub_action_registry: Arc<SubActionRegistry>,
    pub trigger_registry: Arc<TriggerRegistry>,
    pub rt_handle: tokio::runtime::Handle,
    pub bus: Arc<EventBus>,
    pub scheduler: QueueSchedulerHandle,
}

pub(super) struct ScreenDeps {
    pub(super) queue_repo: Arc<dyn QueueRepo>,
    pub(super) actions_service: Arc<ActionsService>,
    pub(super) trigger_registry: Arc<TriggerRegistry>,
    pub(super) rt_handle: tokio::runtime::Handle,
}

#[derive(Default)]
pub(super) struct ScreenModals {
    pub(super) action_form: Option<ActionFormHost>,
    pub(super) history: Option<HistoryModalHost>,
    pub(super) pack_export: Option<PackExportHost>,
}
