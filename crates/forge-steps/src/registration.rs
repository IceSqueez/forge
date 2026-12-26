use std::path::PathBuf;
use std::sync::Arc;

use forge_events::EventPublisher;
use forge_registry::{OsPorts, RegistryError, SubActionRegistry};
use forge_storage::{
    ActionRepo, GlobalsRepo, ScriptRepo, SettingsRepo, TriggerInstanceRepo, UserGlobalsRepo,
};

use crate::core_action_cancel_scheduled::CoreActionCancelScheduledRunner;
use crate::core_action_schedule::CoreActionScheduleRunner;
use crate::core_clipboard_copy::CoreClipboardCopyRunner;
use crate::core_clipboard_read::CoreClipboardReadRunner;
use crate::core_globals_array_append::CoreGlobalsArrayAppendRunner;
use crate::core_globals_array_remove::CoreGlobalsArrayRemoveRunner;
use crate::core_globals_decrement::CoreGlobalsDecrementRunner;
use crate::core_globals_delete::CoreGlobalsDeleteRunner;
use crate::core_globals_get::CoreGlobalsGetRunner;
use crate::core_globals_increment::CoreGlobalsIncrementRunner;
use crate::core_globals_set::CoreGlobalsSetRunner;
use crate::core_globals_toggle::CoreGlobalsToggleRunner;
use crate::core_http::CoreHttpRunner;
use crate::core_log_write::CoreLogWriteRunner;
use crate::core_notify_show::CoreNotifyShowRunner;
use crate::core_queue_clear::CoreQueueClearRunner;
use crate::core_queue_mode::CoreQueueModeRunner;
use crate::core_random_bool::CoreRandomBoolRunner;
use crate::core_random_float::CoreRandomFloatRunner;
use crate::core_random_int::CoreRandomIntRunner;
use crate::core_random_pick::CoreRandomPickRunner;
use crate::core_test_fire_trigger::CoreTestFireTriggerRunner;
use crate::core_time_add::CoreTimeAddRunner;
use crate::core_time_diff::CoreTimeDiffRunner;
use crate::core_url_open::CoreUrlOpenRunner;
use crate::egress::{EgressClient, HttpMethod};
use crate::script_catalog::ScriptCatalog;
use crate::script_emit_event::ScriptEmitEventRunner;
use crate::script_run_named::ScriptRunNamedRunner;
use crate::{
    ChatSendMessageRunner, CoreActionCancelRunner, CoreActionRunRunner, CoreActionStateRunner,
    CoreArgsSetRunner, CoreFileDeleteRunner, CoreFileListRunner, CoreFileReadRunner,
    CoreFileWriteRunner, CoreLogicBreakLoopRunner, CoreLogicContinueLoopRunner,
    CoreLogicIfThenElseRunner, CoreLogicLoopRunner, CoreLogicStopRunner, CoreLogicSwitchCaseRunner,
    CoreLogicWaitRunner, CoreLogicWaitUntilRunner, CoreMathEvaluateRunner, CoreStringConcatRunner,
    CoreStringFormatRunner, CoreStringLengthRunner, CoreStringLowercaseRunner,
    CoreStringRegexMatchRunner, CoreStringReplaceRunner, CoreStringSplitRunner,
    CoreStringSubstringRunner, CoreStringTitlecaseRunner, CoreStringTrimRunner,
    CoreStringUppercaseRunner, CoreTimeFormatRunner, CoreTimeNowRunner, CoreTimeParseRunner,
    CoreTriggerStateRunner, CoreUsersGetVarRunner, CoreUsersIncrementVarRunner,
    CoreUsersSetVarRunner, ScriptRunInlineRunner, ServerBroadcastRunner,
};
use forge_engine::ActionCancelRegistry;
use forge_engine::ConditionGate;
use forge_engine::EngineTunables;
use forge_engine::FrozenTriggers;
use forge_engine::QueueSchedulerHandle;
use forge_engine::ScheduledRunsHandle;

pub fn register_scheduled_run_sub_actions(
    reg: &mut SubActionRegistry,
    scheduled_runs: ScheduledRunsHandle,
) -> Result<(), RegistryError> {
    reg.register(Box::new(CoreActionScheduleRunner::new(
        scheduled_runs.clone(),
    )))?;
    reg.register(Box::new(CoreActionCancelScheduledRunner::new(
        scheduled_runs,
    )))?;
    Ok(())
}

pub struct CoreSubActionDeps {
    pub globals: Arc<dyn GlobalsRepo>,
    pub user_globals: Arc<dyn UserGlobalsRepo>,
    pub scripts: Arc<ScriptCatalog>,
    pub publisher: Arc<dyn EventPublisher>,
    pub settings: Arc<dyn SettingsRepo>,
    pub scheduler: QueueSchedulerHandle,
    pub trigger_instances: Arc<dyn TriggerInstanceRepo>,
    pub trigger_kinds: FrozenTriggers,
    pub actions: Arc<dyn ActionRepo>,
    pub script_repo: Arc<dyn ScriptRepo>,
    pub cancel_registry: Arc<ActionCancelRegistry>,
    pub config: EngineTunables,
    pub assets_root: PathBuf,
    pub os: OsPorts,
}

pub fn register_core_sub_actions(
    reg: &mut SubActionRegistry,
    deps: CoreSubActionDeps,
) -> Result<(), RegistryError> {
    let CoreSubActionDeps {
        globals,
        user_globals,
        scripts,
        publisher,
        settings,
        scheduler,
        trigger_instances,
        trigger_kinds,
        actions,
        script_repo,
        cancel_registry,
        config,
        assets_root,
        os,
    } = deps;
    let condition_gate = Arc::new(ConditionGate::new(&config));

    reg.register(Box::new(CoreArgsSetRunner))?;
    reg.register(Box::new(CoreLogicBreakLoopRunner))?;
    reg.register(Box::new(CoreLogicContinueLoopRunner))?;
    reg.register(Box::new(CoreLogicStopRunner))?;
    reg.register(Box::new(CoreLogicSwitchCaseRunner))?;
    reg.register(Box::new(CoreLogicIfThenElseRunner::new(Arc::clone(
        &condition_gate,
    ))))?;
    reg.register(Box::new(CoreLogicLoopRunner::new(Arc::clone(
        &condition_gate,
    ))))?;
    reg.register(Box::new(CoreLogicWaitUntilRunner::new(condition_gate)))?;
    reg.register(Box::new(CoreQueueModeRunner::pause(scheduler.clone())))?;
    reg.register(Box::new(CoreQueueModeRunner::resume(scheduler.clone())))?;
    reg.register(Box::new(CoreQueueClearRunner::new(scheduler.clone())))?;
    reg.register(Box::new(CoreActionCancelRunner::new(Arc::clone(
        &cancel_registry,
    ))))?;
    reg.register(Box::new(CoreActionStateRunner::enable(Arc::clone(
        &actions,
    ))))?;
    reg.register(Box::new(CoreActionStateRunner::disable(Arc::clone(
        &actions,
    ))))?;
    reg.register(Box::new(CoreActionStateRunner::toggle(Arc::clone(
        &actions,
    ))))?;
    reg.register(Box::new(CoreActionRunRunner::new(Arc::clone(&actions))))?;
    reg.register(Box::new(CoreTriggerStateRunner::enable(Arc::clone(
        &trigger_instances,
    ))))?;
    reg.register(Box::new(CoreTriggerStateRunner::disable(Arc::clone(
        &trigger_instances,
    ))))?;
    reg.register(Box::new(CoreTriggerStateRunner::toggle(Arc::clone(
        &trigger_instances,
    ))))?;
    reg.register(Box::new(CoreTestFireTriggerRunner::new(
        trigger_instances,
        trigger_kinds,
        actions,
        scheduler,
    )))?;
    reg.register(Box::new(CoreGlobalsSetRunner::new(Arc::clone(&globals))))?;
    reg.register(Box::new(CoreGlobalsGetRunner::new(Arc::clone(&globals))))?;
    reg.register(Box::new(CoreGlobalsIncrementRunner::new(Arc::clone(
        &globals,
    ))))?;
    reg.register(Box::new(CoreGlobalsDecrementRunner::new(Arc::clone(
        &globals,
    ))))?;
    reg.register(Box::new(CoreGlobalsToggleRunner::new(Arc::clone(&globals))))?;
    reg.register(Box::new(CoreGlobalsArrayAppendRunner::new(Arc::clone(
        &globals,
    ))))?;
    reg.register(Box::new(CoreGlobalsArrayRemoveRunner::new(Arc::clone(
        &globals,
    ))))?;
    reg.register(Box::new(CoreGlobalsDeleteRunner::new(Arc::clone(&globals))))?;
    reg.register(Box::new(CoreUsersGetVarRunner::new(
        Arc::clone(&globals),
        Arc::clone(&user_globals),
    )))?;
    reg.register(Box::new(CoreUsersSetVarRunner::new(
        Arc::clone(&globals),
        Arc::clone(&user_globals),
    )))?;
    reg.register(Box::new(CoreUsersIncrementVarRunner::new(
        Arc::clone(&globals),
        user_globals,
    )))?;
    reg.register(Box::new(CoreLogicWaitRunner))?;
    reg.register(Box::new(CoreLogWriteRunner))?;
    reg.register(Box::new(CoreFileReadRunner::new(assets_root.clone())))?;
    reg.register(Box::new(CoreFileWriteRunner::new(assets_root.clone())))?;
    reg.register(Box::new(CoreFileDeleteRunner::new(assets_root.clone())))?;
    reg.register(Box::new(CoreFileListRunner::new(assets_root)))?;
    reg.register(Box::new(CoreRandomIntRunner))?;
    reg.register(Box::new(CoreRandomFloatRunner))?;
    reg.register(Box::new(CoreRandomBoolRunner))?;
    reg.register(Box::new(CoreRandomPickRunner))?;
    reg.register(Box::new(CoreMathEvaluateRunner::new()))?;
    reg.register(Box::new(ChatSendMessageRunner))?;
    reg.register(Box::new(ScriptRunNamedRunner::new(
        Arc::clone(&scripts),
        Arc::clone(&globals),
        Arc::clone(&publisher),
        Arc::clone(&settings),
        Arc::clone(&script_repo),
    )))?;
    reg.register(Box::new(ScriptRunInlineRunner::new(
        Arc::clone(&scripts),
        Arc::clone(&globals),
        Arc::clone(&publisher),
        Arc::clone(&settings),
    )))?;
    reg.register(Box::new(ScriptEmitEventRunner::new(Arc::clone(&publisher))))?;
    reg.register(Box::new(ServerBroadcastRunner::new(Arc::clone(&publisher))))?;
    reg.register(Box::new(CoreStringConcatRunner))?;
    reg.register(Box::new(CoreStringSubstringRunner))?;
    reg.register(Box::new(CoreStringReplaceRunner))?;
    reg.register(Box::new(CoreStringLowercaseRunner))?;
    reg.register(Box::new(CoreStringUppercaseRunner))?;
    reg.register(Box::new(CoreStringTitlecaseRunner))?;
    reg.register(Box::new(CoreStringTrimRunner))?;
    reg.register(Box::new(CoreStringSplitRunner))?;
    reg.register(Box::new(CoreStringLengthRunner))?;
    reg.register(Box::new(CoreStringRegexMatchRunner))?;
    reg.register(Box::new(CoreStringFormatRunner))?;
    reg.register(Box::new(CoreTimeNowRunner))?;
    reg.register(Box::new(CoreTimeFormatRunner))?;
    reg.register(Box::new(CoreTimeDiffRunner))?;
    reg.register(Box::new(CoreTimeAddRunner))?;
    reg.register(Box::new(CoreTimeParseRunner))?;
    reg.register(Box::new(CoreNotifyShowRunner::new(os.notify)))?;
    reg.register(Box::new(CoreClipboardCopyRunner::new(Arc::clone(
        &os.clipboard,
    ))))?;
    reg.register(Box::new(CoreClipboardReadRunner::new(os.clipboard)))?;
    reg.register(Box::new(CoreUrlOpenRunner::new(os.url_open)))?;

    let egress =
        Arc::new(EgressClient::new().map_err(|e| RegistryError::RunnerInit(e.to_string()))?);
    for method in [
        HttpMethod::Get,
        HttpMethod::Post,
        HttpMethod::Put,
        HttpMethod::Patch,
        HttpMethod::Delete,
    ] {
        reg.register(Box::new(CoreHttpRunner::new(
            method,
            Arc::clone(&settings),
            Arc::clone(&egress),
        )))?;
    }
    Ok(())
}
