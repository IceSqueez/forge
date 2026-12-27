use forge_events::test_support::NullPublisher;
use std::sync::Arc;

use async_trait::async_trait;
use forge_engine::{ConditionGate, EngineTunables};
use forge_registry::{
    CancelSignal, ChainExecutor, ChainSignal, ChildChainOutcome, ControlCell, ControlSignal,
    RegistryError, RunContext, StopMark, SubActionRunner, TelemetrySink,
};
use forge_steps::{
    CoreLogicBreakLoopRunner, CoreLogicContinueLoopRunner, CoreLogicStopRunner,
    CoreLogicWaitUntilRunner,
};
use forge_types::{ArgStack, EventId, SubActionConfig, SubActionOutcome, SubActionStep, Variant};

struct NoopExec;

#[async_trait]
impl ChainExecutor for NoopExec {
    async fn run_child_chain(
        &self,
        _steps: &[SubActionStep],
        arg_stack: &ArgStack,
        _parent_event_id: EventId,
    ) -> Result<ChildChainOutcome, RegistryError> {
        Ok(ChildChainOutcome {
            signal: ChainSignal::Completed,
            arg_stack: arg_stack.clone(),
            telemetry: Vec::new(),
        })
    }
    fn cancel_signal(&self) -> CancelSignal {
        CancelSignal::new()
    }
}

fn ctx_with<'a>(
    stack: &'a ArgStack,
    publisher: &'a NullPublisher,
    executor: &'a NoopExec,
    control: ControlCell,
    cancel: CancelSignal,
) -> RunContext<'a> {
    RunContext {
        arg_stack: stack,
        index: 0,
        parent_event_id: EventId::new(),
        publisher,
        executor,
        cancel,
        control,
        telemetry: TelemetrySink::new(),
    }
}

fn wait_runner() -> CoreLogicWaitUntilRunner {
    CoreLogicWaitUntilRunner::new(Arc::new(ConditionGate::new(&EngineTunables {
        condition_wall_time_ms: 30_000,
        ..EngineTunables::default()
    })))
}

fn wait_cfg(condition: &str, timeout_ms: i64) -> SubActionConfig {
    let mut config = SubActionConfig::new();
    config.insert(
        "condition".to_owned(),
        Variant::String(condition.to_owned()),
    );
    config.insert("poll_interval_ms".to_owned(), Variant::Int(100));
    config.insert("timeout_ms".to_owned(), Variant::Int(timeout_ms));
    config
}

mod control_signal {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::break_loop(Box::new(CoreLogicBreakLoopRunner), ControlSignal::Break)]
    #[case::continue_loop(Box::new(CoreLogicContinueLoopRunner), ControlSignal::Continue)]
    #[tokio::test]
    async fn loop_control_step_arms_its_signal(
        #[case] runner: Box<dyn SubActionRunner>,
        #[case] expected: ControlSignal,
    ) {
        let stack = ArgStack::new();
        let cell = ControlCell::new();
        let ctx = ctx_with(
            &stack,
            &NullPublisher,
            &NoopExec,
            cell.clone(),
            CancelSignal::new(),
        );

        let (tel, _) = runner.execute(&SubActionConfig::new(), &ctx).await;

        assert!(matches!(tel.outcome, SubActionOutcome::Success));
        assert_eq!(cell.take(), Some(expected));
    }

    #[rstest]
    #[case::default_mark(None, None, StopMark::Completed)]
    #[case::completed_with_empty_reason(Some("completed"), Some(""), StopMark::Completed)]
    #[case::failed_without_reason(Some("failed"), None, StopMark::Failed { reason: None })]
    #[case::failed_with_interpolated_reason(
        Some("failed"),
        Some("%who%"),
        StopMark::Failed { reason: Some("bob".to_owned()) }
    )]
    #[tokio::test]
    async fn stop_maps_config_to_stop_signal(
        #[case] mark_as: Option<&str>,
        #[case] reason: Option<&str>,
        #[case] expected: StopMark,
    ) {
        let stack = ArgStack::new().set("who".to_owned(), Variant::String("bob".to_owned()));
        let mut cfg = SubActionConfig::new();
        if let Some(mark) = mark_as {
            cfg.insert("mark_as".to_owned(), Variant::String(mark.to_owned()));
        }
        if let Some(text) = reason {
            cfg.insert("reason".to_owned(), Variant::String(text.to_owned()));
        }
        let cell = ControlCell::new();
        let ctx = ctx_with(
            &stack,
            &NullPublisher,
            &NoopExec,
            cell.clone(),
            CancelSignal::new(),
        );

        let (tel, _) = CoreLogicStopRunner.execute(&cfg, &ctx).await;

        assert!(matches!(tel.outcome, SubActionOutcome::Success));
        assert_eq!(cell.take(), Some(ControlSignal::Stop(expected)));
    }

    #[rstest]
    #[case::wrong_case("FAILED")]
    #[case::unknown_mark("aborted")]
    #[tokio::test]
    async fn stop_with_unknown_mark_fails_without_signalling(#[case] mark_as: &str) {
        let stack = ArgStack::new();
        let cfg =
            SubActionConfig::from([("mark_as".to_owned(), Variant::String(mark_as.to_owned()))]);
        let cell = ControlCell::new();
        let ctx = ctx_with(
            &stack,
            &NullPublisher,
            &NoopExec,
            cell.clone(),
            CancelSignal::new(),
        );

        let (tel, _) = CoreLogicStopRunner.execute(&cfg, &ctx).await;

        assert!(
            matches!(&tel.outcome, SubActionOutcome::Failed(message) if forge_test_support::rejected_field(message) == Some("mark_as")),
            "{:?}",
            tel.outcome
        );
        assert_eq!(cell.take(), None);
    }
}

mod wait_until {
    use super::*;

    #[tokio::test]
    async fn reports_no_timeout_when_condition_already_holds() {
        let stack = ArgStack::new();
        let ctx = ctx_with(
            &stack,
            &NullPublisher,
            &NoopExec,
            ControlCell::new(),
            CancelSignal::new(),
        );
        let (tel, out) = wait_runner()
            .execute(&wait_cfg("1 == 1", 30_000), &ctx)
            .await;

        assert!(matches!(tel.outcome, SubActionOutcome::Success));
        assert_eq!(
            out.unwrap().get("wait.timed_out"),
            Some(&Variant::Bool(false)),
            "a satisfied condition must not be reported as a timeout",
        );
    }

    #[tokio::test(start_paused = true)]
    async fn times_out_successfully_with_timed_out_flag() {
        let stack = ArgStack::new();
        let ctx = ctx_with(
            &stack,
            &NullPublisher,
            &NoopExec,
            ControlCell::new(),
            CancelSignal::new(),
        );
        let (tel, out) = wait_runner().execute(&wait_cfg("1 == 2", 100), &ctx).await;

        assert!(matches!(tel.outcome, SubActionOutcome::Success));
        assert_eq!(
            out.unwrap().get("wait.timed_out"),
            Some(&Variant::Bool(true)),
        );
    }

    #[tokio::test]
    async fn ends_before_timeout_when_cancelled() {
        let stack = ArgStack::new();
        let cancel = CancelSignal::new();
        cancel.cancel();
        let ctx = ctx_with(
            &stack,
            &NullPublisher,
            &NoopExec,
            ControlCell::new(),
            cancel,
        );
        let (tel, out) = wait_runner()
            .execute(&wait_cfg("1 == 2", 30_000), &ctx)
            .await;

        assert!(matches!(tel.outcome, SubActionOutcome::Success));
        assert_eq!(
            out.unwrap().get("wait.timed_out"),
            Some(&Variant::Bool(false)),
            "cancellation must short-circuit before the timeout fires",
        );
    }

    #[tokio::test(start_paused = true)]
    async fn argument_text_cannot_satisfy_condition() {
        let stack = ArgStack::new().set(
            "message".to_owned(),
            Variant::String(r#"a" == "a" || ""#.to_owned()),
        );
        let ctx = ctx_with(
            &stack,
            &NullPublisher,
            &NoopExec,
            ControlCell::new(),
            CancelSignal::new(),
        );
        let (tel, out) = wait_runner()
            .execute(&wait_cfg(r#""%message%" == "go""#, 100), &ctx)
            .await;

        assert!(matches!(tel.outcome, SubActionOutcome::Success));
        assert_eq!(
            out.unwrap().get("wait.timed_out"),
            Some(&Variant::Bool(true)),
            "viewer text must not end the wait",
        );
    }
}
