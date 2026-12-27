#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use forge_events::test_support::NullPublisher;
use forge_storage::test_support::MemoryActions;
use forge_test_support::{code_of, failure_message, verbatim_arg};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use forge_registry::{
    CancelSignal, ChainExecutor, ChainSignal, ChildChainOutcome, RegistryError, RunContext,
    SubActionRunner,
};
use forge_steps::CoreActionRunRunner;
use forge_types::{
    Action, ActionId, ArgStack, EventId, ExecutionMode, QueueId, SubActionConfig, SubActionOutcome,
    SubActionStep, Variant,
};

enum ExecResponse {
    Signal(ChainSignal),
    DepthExceeded,
}

struct Recorded {
    step_kinds: Vec<String>,
    args: BTreeMap<String, Variant>,
}

struct MockChainExecutor {
    response: ExecResponse,
    calls: AtomicUsize,
    recorded: Mutex<Option<Recorded>>,
}

impl MockChainExecutor {
    fn with_signal(signal: ChainSignal) -> Self {
        Self {
            response: ExecResponse::Signal(signal),
            calls: AtomicUsize::new(0),
            recorded: Mutex::new(None),
        }
    }

    fn completing() -> Self {
        Self::with_signal(ChainSignal::Completed)
    }

    fn depth_exceeded() -> Self {
        Self {
            response: ExecResponse::DepthExceeded,
            calls: AtomicUsize::new(0),
            recorded: Mutex::new(None),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn recorded_args(&self) -> BTreeMap<String, Variant> {
        self.recorded
            .lock()
            .unwrap()
            .as_ref()
            .expect("run_child_chain was never called")
            .args
            .clone()
    }

    fn recorded_step_kinds(&self) -> Vec<String> {
        self.recorded
            .lock()
            .unwrap()
            .as_ref()
            .expect("run_child_chain was never called")
            .step_kinds
            .clone()
    }
}

#[async_trait]
impl ChainExecutor for MockChainExecutor {
    async fn run_child_chain(
        &self,
        steps: &[SubActionStep],
        arg_stack: &ArgStack,
        _parent_event_id: EventId,
    ) -> Result<ChildChainOutcome, RegistryError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.recorded.lock().unwrap() = Some(Recorded {
            step_kinds: steps.iter().map(|s| s.kind_id.clone()).collect(),
            args: arg_stack.snapshot(),
        });
        match &self.response {
            ExecResponse::DepthExceeded => Err(RegistryError::DepthExceeded(8)),
            ExecResponse::Signal(signal) => Ok(ChildChainOutcome {
                signal: signal.clone(),
                arg_stack: arg_stack.clone(),
                telemetry: Vec::new(),
            }),
        }
    }

    fn cancel_signal(&self) -> CancelSignal {
        CancelSignal::new()
    }
}

fn target_with_steps(kinds: &[&str]) -> Action {
    forge_test_support::sequential_action(
        ActionId::new(),
        "target",
        QueueId::new(),
        kinds
            .iter()
            .map(|k| SubActionStep {
                kind_id: (*k).to_owned(),
                config: SubActionConfig::new(),
                enabled: true,
                continue_on_error: false,
                condition: None,
                label: None,
            })
            .collect(),
    )
}

fn cfg(action_id: &str) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert(
        "action_id".to_owned(),
        Variant::String(action_id.to_owned()),
    );
    c
}

fn cfg_inherit(action_id: &str, inherit: bool) -> SubActionConfig {
    let mut c = cfg(action_id);
    c.insert("inherit_args".to_owned(), Variant::Bool(inherit));
    c
}

fn stack_with(pairs: &[(&str, &str)]) -> ArgStack {
    let mut s = ArgStack::new();
    for (k, v) in pairs {
        s = s.set((*k).to_owned(), Variant::String((*v).to_owned()));
    }
    s
}

async fn run(
    runner: &CoreActionRunRunner,
    config: &SubActionConfig,
    parent_stack: &ArgStack,
    executor: &dyn ChainExecutor,
) -> SubActionOutcome {
    let ctx = RunContext {
        arg_stack: parent_stack,
        index: 0,
        parent_event_id: EventId::new(),
        publisher: &NullPublisher,
        executor,
        cancel: CancelSignal::new(),
        control: forge_registry::ControlCell::new(),
        telemetry: forge_registry::TelemetrySink::new(),
    };
    runner.execute(config, &ctx).await.0.outcome
}

mod child_chain {
    use super::*;

    #[tokio::test]
    async fn runs_target_steps_in_order() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let target = target_with_steps(&["core.log.write", "twitch.chat.send_message"]);
        let id = target.id;
        repo.seed(target);

        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::completing();
        let outcome = run(&runner, &cfg(&id.to_string()), &ArgStack::new(), &executor).await;

        assert!(matches!(outcome, SubActionOutcome::Success));
        assert_eq!(executor.call_count(), 1);
        assert_eq!(
            executor.recorded_step_kinds(),
            vec!["core.log.write", "twitch.chat.send_message"],
        );
    }

    #[tokio::test]
    async fn runs_concurrent_target_steps_as_one_sequential_chain() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let mut target = target_with_steps(&["step.a", "step.b", "step.c"]);
        target.concurrent = true;
        let id = target.id;
        repo.seed(target);
        let runner = CoreActionRunRunner::new(repo);

        let executor = MockChainExecutor::completing();
        let outcome = run(&runner, &cfg(&id.to_string()), &ArgStack::new(), &executor).await;

        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        assert_eq!(
            (executor.call_count(), executor.recorded_step_kinds()),
            (
                1,
                vec![
                    "step.a".to_owned(),
                    "step.b".to_owned(),
                    "step.c".to_owned()
                ]
            ),
            "a concurrent target must still run its steps as one sequential chain"
        );
    }

    #[tokio::test]
    async fn runs_one_step_of_random_pick_target() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let mut target = target_with_steps(&["step.a", "step.b", "step.c"]);
        target.execution_mode = ExecutionMode::RandomPick;
        let id = target.id;
        repo.seed(target);
        let runner = CoreActionRunRunner::new(repo);

        for _ in 0..20 {
            let executor = MockChainExecutor::completing();
            let outcome = run(&runner, &cfg(&id.to_string()), &ArgStack::new(), &executor).await;
            assert!(matches!(outcome, SubActionOutcome::Success));
            let kinds = executor.recorded_step_kinds();
            assert_eq!(
                kinds.len(),
                1,
                "a random pick must run one step, ran {kinds:?}"
            );
            assert!(["step.a", "step.b", "step.c"].contains(&kinds[0].as_str()));
        }
    }

    #[tokio::test]
    async fn succeeds_for_random_pick_target_without_steps() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let mut target = target_with_steps(&[]);
        target.execution_mode = ExecutionMode::RandomPick;
        let id = target.id;
        repo.seed(target);
        let runner = CoreActionRunRunner::new(repo);

        let executor = MockChainExecutor::completing();
        let outcome = run(&runner, &cfg(&id.to_string()), &ArgStack::new(), &executor).await;
        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
    }
}

mod inherit_args {
    use super::*;

    #[tokio::test]
    async fn passes_parent_args_by_default() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let target = target_with_steps(&["core.log.write"]);
        let id = target.id;
        repo.seed(target);

        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::completing();
        let parent = stack_with(&[("user", "alice")]);
        run(&runner, &cfg(&id.to_string()), &parent, &executor).await;

        assert_eq!(
            executor.recorded_args().get("user"),
            Some(&Variant::String("alice".to_owned())),
            "inherited child stack must carry the parent arg",
        );
    }

    #[tokio::test]
    async fn starts_child_with_fresh_stack_when_off() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let target = target_with_steps(&["core.log.write"]);
        let id = target.id;
        repo.seed(target);

        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::completing();
        let parent = stack_with(&[("user", "alice")]);
        run(
            &runner,
            &cfg_inherit(&id.to_string(), false),
            &parent,
            &executor,
        )
        .await;

        assert!(
            executor.recorded_args().is_empty(),
            "a non-inheriting child must not see any parent arg, got {:?}",
            executor.recorded_args(),
        );
    }
}

mod child_signal {
    use super::*;
    use rstest::rstest;

    async fn outcome_for(signal: ChainSignal) -> SubActionOutcome {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let target = target_with_steps(&["core.log.write"]);
        let id = target.id;
        repo.seed(target);
        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::with_signal(signal);
        run(&runner, &cfg(&id.to_string()), &ArgStack::new(), &executor).await
    }

    #[rstest]
    #[case::completed(ChainSignal::Completed)]
    #[case::stop(ChainSignal::Stop(Default::default()))]
    #[case::break_loop(ChainSignal::Break)]
    #[case::continue_loop(ChainSignal::Continue)]
    #[tokio::test]
    async fn maps_to_success(#[case] signal: ChainSignal) {
        assert_eq!(outcome_for(signal).await, SubActionOutcome::Success);
    }

    #[rstest]
    #[case::error(ChainSignal::Error(forge_types::VerbatimText::new("boom").into()), "boom")]
    #[case::aborted(ChainSignal::Aborted, "core.action_run_cancelled")]
    #[tokio::test]
    async fn maps_to_failure(#[case] signal: ChainSignal, #[case] expected: &str) {
        let outcome = outcome_for(signal).await;

        assert!(
            matches!(&outcome, SubActionOutcome::Failed(m) if m.code_or_text() == expected),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn depth_exceeded_fails_as_nesting_too_deep() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let target = target_with_steps(&["core.log.write"]);
        let id = target.id;
        repo.seed(target);

        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::depth_exceeded();
        let outcome = run(&runner, &cfg(&id.to_string()), &ArgStack::new(), &executor).await;

        assert_eq!(
            code_of(failure_message(&outcome)),
            "core.action_nesting_too_deep"
        );
    }
}

mod refusal {
    use super::*;

    #[tokio::test]
    async fn unknown_id_fails_naming_it_without_running_child() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let missing = ActionId::new();

        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::completing();
        let outcome = run(
            &runner,
            &cfg(&missing.to_string()),
            &ArgStack::new(),
            &executor,
        )
        .await;

        let refusal = failure_message(&outcome);
        assert_eq!(code_of(refusal), "core.unknown_action");
        assert_eq!(
            verbatim_arg(refusal, "action"),
            Some(missing.to_string().as_str())
        );
        assert_eq!(
            executor.call_count(),
            0,
            "an unknown target must short-circuit before the child chain",
        );
    }

    #[tokio::test]
    async fn disabled_target_fails_naming_it_without_running_child() {
        let repo = std::sync::Arc::new(MemoryActions::default());
        let mut target = target_with_steps(&["core.log.write"]);
        target.enabled = false;
        let id = target.id;
        repo.seed(target);
        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::completing();

        let outcome = run(&runner, &cfg(&id.to_string()), &ArgStack::new(), &executor).await;

        let refusal = failure_message(&outcome);
        assert_eq!(code_of(refusal), "core.action_run_disabled");
        assert_eq!(verbatim_arg(refusal, "action"), Some("target"));
        assert_eq!(executor.call_count(), 0);
    }

    #[tokio::test]
    async fn unparseable_id_fails_naming_field_without_running_child() {
        const SENTINEL: &str = "not-a-ulid-a-viewer-typed-this";
        let repo = std::sync::Arc::new(MemoryActions::default());

        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::completing();
        let outcome = run(&runner, &cfg(SENTINEL), &ArgStack::new(), &executor).await;

        let SubActionOutcome::Failed(msg) = outcome else {
            panic!("an unparseable action_id must fail, got {outcome:?}");
        };
        assert_eq!(
            msg,
            forge_registry::plain_field_problem(
                "core.action.run",
                "action_id",
                "config.unknown_entry"
            ),
            "the failure must name the field without echoing the value"
        );
        assert_eq!(executor.call_count(), 0);
    }

    #[tokio::test]
    async fn lookup_error_fails_as_storage_failure_without_running_child() {
        let repo = std::sync::Arc::new(MemoryActions::failing_get());
        let id = ActionId::new();

        let runner = CoreActionRunRunner::new(repo);
        let executor = MockChainExecutor::completing();
        let outcome = run(&runner, &cfg(&id.to_string()), &ArgStack::new(), &executor).await;

        let refusal = failure_message(&outcome);
        assert_eq!(code_of(refusal), "core.storage_failed");
        assert!(refusal.detail().is_some());
        assert_eq!(executor.call_count(), 0);
    }
}

mod validate_config {
    use super::*;
    use rstest::rstest;

    #[test]
    fn accepts_action_id() {
        let runner = CoreActionRunRunner::new(std::sync::Arc::new(MemoryActions::default()));
        assert!(
            runner
                .validate_config(&cfg("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
                .is_ok()
        );
    }

    #[rstest]
    #[case::empty(cfg(""))]
    #[case::missing(SubActionConfig::new())]
    fn rejects_absent_action_id(#[case] config: SubActionConfig) {
        let runner = CoreActionRunRunner::new(std::sync::Arc::new(MemoryActions::default()));

        assert!(runner.validate_config(&config).is_err());
    }
}
