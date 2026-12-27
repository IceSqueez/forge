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
use forge_engine::ScriptCatalog;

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

#[cfg(test)]
mod tests {
    use super::{
        CoreActionScheduleRunner, CoreHttpRunner, CoreLogicIfThenElseRunner, CoreLogicLoopRunner,
        CoreLogicSwitchCaseRunner, CoreLogicWaitRunner, CoreLogicWaitUntilRunner,
        CoreNotifyShowRunner, CoreStringLengthRunner, CoreStringTrimRunner, CoreTimeAddRunner,
        CoreTimeDiffRunner, CoreTimeNowRunner,
    };
    use crate::egress::{EgressClient, HttpMethod};
    use crate::test_support::sandboxed_backend;
    use forge_engine::ConditionGate;
    use forge_engine::EngineTunables;
    use forge_engine::TimerTickDescriptor;
    use forge_events::test_support::NullPublisher;

    use forge_registry::{
        DurationBounds, FormField, RegistryError, RunContext, SubActionRunner,
        TriggerKindDescriptor,
    };

    use forge_types::{ArgStack, EventId, SubActionConfig, SubActionOutcome, Variant};
    use rstest::rstest;
    use std::sync::Arc;

    mod flow_control {
        use super::*;

        fn composite(name: &str) -> Box<dyn SubActionRunner> {
            let gate = Arc::new(ConditionGate::new(&EngineTunables::default()));
            match name {
                "if_then_else" => Box::new(CoreLogicIfThenElseRunner::new(gate)),
                "loop" => Box::new(CoreLogicLoopRunner::new(gate)),
                "switch_case" => Box::new(CoreLogicSwitchCaseRunner),
                other => panic!("unknown composite {other}"),
            }
        }

        fn chain_field(runner: &dyn SubActionRunner, key: &str) -> Option<FormField> {
            runner.config_fields().into_iter().find(|f| match f {
                FormField::SubChain { key: k, .. } | FormField::CaseList { key: k, .. } => {
                    *k == key
                }
                _ => false,
            })
        }

        #[rstest]
        #[case::then_branch("if_then_else", "then_chain")]
        #[case::else_branch("if_then_else", "else_chain")]
        #[case::loop_body("loop", "body")]
        #[case::switch_default("switch_case", "default_chain")]
        fn declares_nested_sub_chain(#[case] runner: &str, #[case] key: &str) {
            let found = chain_field(composite(runner).as_ref(), key);
            assert!(
                matches!(found, Some(FormField::SubChain { .. })),
                "{found:?}"
            );
        }

        #[test]
        fn switch_declares_case_list() {
            let found = chain_field(composite("switch_case").as_ref(), "cases");
            assert!(
                matches!(found, Some(FormField::CaseList { .. })),
                "{found:?}"
            );
        }
    }

    mod duration_field {
        use super::*;

        fn duration_bounds_of(fields: Vec<FormField>, key: &str) -> Option<DurationBounds> {
            fields.into_iter().find_map(|field| match field {
                FormField::Duration { key: k, bounds, .. } if k == key => Some(bounds),
                FormField::Optional { inner, .. } => duration_bounds_of(vec![*inner], key),
                _ => None,
            })
        }

        async fn fields_of(owner: &str) -> Vec<FormField> {
            let gate = Arc::new(ConditionGate::new(&EngineTunables::default()));
            let backend = sandboxed_backend().await.map(Arc::new);
            match owner {
                "core.logic.wait" => CoreLogicWaitRunner.config_fields(),
                "core.logic.wait_until" => CoreLogicWaitUntilRunner::new(gate).config_fields(),
                "core.notify.show" => {
                    CoreNotifyShowRunner::new(forge_registry::OsPorts::unavailable().notify)
                        .config_fields()
                }
                "core.http" => CoreHttpRunner::new(
                    HttpMethod::Get,
                    forge_storage::DataProvider::settings_repo(&**backend),
                    Arc::new(EgressClient::new().unwrap()),
                )
                .config_fields(),
                "core.action.schedule" => {
                    let (scheduled_runs, _start) = forge_engine::reserve_scheduled_runs(
                        forge_storage::DataProvider::scheduled_run_repo(&**backend),
                        Arc::new(forge_types::SystemWallClock),
                    );
                    CoreActionScheduleRunner::new(scheduled_runs).config_fields()
                }
                "timer.tick" => TimerTickDescriptor.config_fields(),
                other => panic!("unknown owner {other}"),
            }
        }

        #[rstest]
        #[case::wait("core.logic.wait", "ms", DurationBounds::in_millis(0, 60_000))]
        #[case::wait_until_poll(
            "core.logic.wait_until",
            "poll_interval_ms",
            DurationBounds::in_millis(100, 30_000)
        )]
        #[case::wait_until_timeout(
            "core.logic.wait_until",
            "timeout_ms",
            DurationBounds::in_millis(100, 600_000)
        )]
        #[case::notify_timeout(
            "core.notify.show",
            "timeout_ms",
            DurationBounds::in_millis(1_000, 60_000)
        )]
        #[case::http_timeout("core.http", "timeout_ms", DurationBounds::in_millis(100, 60_000))]
        #[case::schedule_late_tolerance(
            "core.action.schedule",
            "late_tolerance_minutes",
            DurationBounds::in_minutes(2, 525_600)
        )]
        #[case::timer_interval(
            "timer.tick",
            "interval_minutes",
            DurationBounds::in_minutes(1, 1_440)
        )]
        #[tokio::test]
        async fn keeps_stored_key_base_with_bounds(
            #[case] owner: &str,
            #[case] key: &str,
            #[case] expected: DurationBounds,
        ) {
            assert_eq!(
                duration_bounds_of(fields_of(owner).await, key),
                Some(expected)
            );
        }
    }

    mod unknown_choice {
        use super::*;

        fn datetime(text: &str) -> Variant {
            Variant::Datetime(
                time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
                    .unwrap(),
            )
        }

        fn choice_case(
            name: &str,
        ) -> (&'static dyn SubActionRunner, &'static str, SubActionConfig) {
            let (runner, key, bad, base): (
                &'static dyn SubActionRunner,
                _,
                _,
                Vec<(&str, Variant)>,
            ) = match name {
                "time_add_unit" => (
                    &CoreTimeAddRunner,
                    "unit",
                    "weeks",
                    vec![
                        ("base", datetime("2024-01-01T00:00:00Z")),
                        ("add_amount", Variant::Int(5)),
                    ],
                ),
                "time_diff_unit" => (
                    &CoreTimeDiffRunner,
                    "unit",
                    "months",
                    vec![
                        ("from", datetime("2024-01-01T00:00:00Z")),
                        ("to", datetime("2024-02-01T00:00:00Z")),
                    ],
                ),
                "trim_mode" => (
                    &CoreStringTrimRunner,
                    "mode",
                    "middle",
                    vec![("source", Variant::String("  hi  ".to_owned()))],
                ),
                "length_mode" => (
                    &CoreStringLengthRunner,
                    "mode",
                    "graphemes",
                    vec![("source", Variant::String("hi".to_owned()))],
                ),
                "now_format" => (&CoreTimeNowRunner, "format", "rfc2822", Vec::new()),
                other => panic!("unknown case {other}"),
            };
            let mut config = SubActionConfig::new();
            for (field, value) in base {
                config.insert(field.to_owned(), value);
            }
            config.insert(key.to_owned(), Variant::String(bad.to_owned()));
            (runner, key, config)
        }

        #[rstest]
        #[case::time_add_unit("time_add_unit")]
        #[case::time_diff_unit("time_diff_unit")]
        #[case::trim_mode("trim_mode")]
        #[case::length_mode("length_mode")]
        #[case::now_format("now_format")]
        fn fails_validation_naming_field(#[case] name: &str) {
            let (runner, key, config) = choice_case(name);
            assert!(matches!(
                runner.validate_config(&config),
                Err(RegistryError::InvalidConfig(problem))
                    if problem.field.as_deref() == Some(key)
            ));
        }

        #[rstest]
        #[case::time_add_unit("time_add_unit")]
        #[case::time_diff_unit("time_diff_unit")]
        #[case::trim_mode("trim_mode")]
        #[case::length_mode("length_mode")]
        #[case::now_format("now_format")]
        #[tokio::test]
        async fn fails_run_naming_field_without_variables(#[case] name: &str) {
            let (runner, key, config) = choice_case(name);
            let stack = ArgStack::new();
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
            let (telemetry, produced) = runner.execute(&config, &ctx).await;
            assert!(
                matches!(&telemetry.outcome, SubActionOutcome::Failed(reason) if forge_test_support::rejected_field(reason) == Some(key)),
                "{:?}",
                telemetry.outcome
            );
            assert!(produced.is_none());
        }
    }
}
