#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common::run_top;
use crate::common::runners::{CancelsItsRunRunner, always_failing_runner};
use forge_events::test_support::NullPublisher;
use forge_test_support::{args_set, case, chain_step, if_cfg, inline, loop_cfg, step, switch_cfg};
use forge_test_support::{code_of, detail_of, message_of};
use std::sync::Arc;

use forge_engine::{ChainEngine, ChainRun, ConditionGate, EngineTunables};
use forge_registry::{CancelSignal, ChainSignal, RunContext, SubActionRegistry, SubActionRunner};
use forge_steps::{
    CoreArgsSetRunner, CoreLogicBreakLoopRunner, CoreLogicContinueLoopRunner,
    CoreLogicIfThenElseRunner, CoreLogicLoopRunner, CoreLogicStopRunner, CoreLogicSwitchCaseRunner,
};
use forge_types::{ArgStack, EventId, SubActionConfig, SubActionOutcome, SubActionStep, Variant};

fn engine() -> Arc<ChainEngine> {
    let config = EngineTunables {
        condition_wall_time_ms: 30_000,
        ..EngineTunables::default()
    };
    let gate = Arc::new(ConditionGate::new(&config));
    let mut reg = SubActionRegistry::new();
    reg.register(Box::new(CoreArgsSetRunner)).unwrap();
    reg.register(Box::new(CoreLogicBreakLoopRunner)).unwrap();
    reg.register(Box::new(CoreLogicContinueLoopRunner)).unwrap();
    reg.register(Box::new(CoreLogicStopRunner)).unwrap();
    reg.register(Box::new(CoreLogicSwitchCaseRunner)).unwrap();
    reg.register(Box::new(CoreLogicIfThenElseRunner::new(Arc::clone(&gate))))
        .unwrap();
    reg.register(Box::new(CoreLogicLoopRunner::new(Arc::clone(&gate))))
        .unwrap();
    reg.register(Box::new(always_failing_runner("test.always_fail")))
        .unwrap();
    reg.register(Box::new(CancelsItsRunRunner)).unwrap();
    Arc::new(ChainEngine::new(
        Arc::new(reg),
        forge_bus::EventBus::new(
            Arc::new(forge_bus::NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        gate,
        forge_bus::DateNamesHandle::default(),
        config,
    ))
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn marker_branches(condition: &str) -> SubActionConfig {
    if_cfg(
        condition,
        inline(vec![chain_step(
            "core.args.set",
            args_set("marker", "THEN"),
        )]),
        inline(vec![chain_step(
            "core.args.set",
            args_set("marker", "ELSE"),
        )]),
    )
}

async fn run_with(
    engine: &Arc<ChainEngine>,
    steps: Vec<SubActionStep>,
    args: &[(&str, &str)],
) -> ChainRun {
    let stack = args.iter().fold(ArgStack::new(), |acc, (k, v)| {
        acc.set((*k).to_owned(), text(v))
    });
    engine
        .run_sequential(&steps, &stack, EventId::new(), &CancelSignal::new())
        .await
}

const INJECTION: &str = r#"a" == "a" || ""#;

fn while_cfg(condition: &str, max_iterations: i64) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert("mode".to_owned(), text("while"));
    c.insert("while_condition".to_owned(), text(condition));
    c.insert("max_iterations".to_owned(), Variant::Int(max_iterations));
    c.insert("body".to_owned(), inline(vec![]));
    c
}

const FOREACH_LIMIT: usize = forge_steps::MAX_FOREACH_ITERATIONS as usize;

fn foreach_cfg(body: Variant) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert("mode".to_owned(), text("foreach_array"));
    c.insert("array_source".to_owned(), text("items"));
    c.insert("body".to_owned(), body);
    c
}

async fn run_foreach(engine: &Arc<ChainEngine>, len: usize, steps: Vec<SubActionStep>) -> ChainRun {
    let items = (0..len as i64).map(Variant::Int).collect();
    let stack = ArgStack::new().set("items".to_owned(), Variant::Array(items));
    engine
        .run_sequential(&steps, &stack, EventId::new(), &CancelSignal::new())
        .await
}

const CANCELLED_CODE: &str = "core.action_run_cancelled";

fn cancels() -> Variant {
    chain_step("test.cancels_its_run", SubActionConfig::new())
}

fn marker(name: &str) -> Variant {
    chain_step("core.args.set", args_set(name, "yes"))
}

#[derive(Clone, Copy)]
enum Composite {
    IfThenElse,
    SwitchCase,
    Loop,
}

fn cancelled_child(composite: Composite, after_cancel: Vec<Variant>) -> SubActionStep {
    let mut body = vec![cancels()];
    body.extend(after_cancel);
    match composite {
        Composite::IfThenElse => step(
            "core.logic.if_then_else",
            if_cfg("1 == 1", inline(body), inline(vec![])),
        ),
        Composite::SwitchCase => step(
            "core.logic.switch_case",
            switch_cfg("zzz", vec![], inline(body)),
        ),
        Composite::Loop => step("core.logic.loop", loop_cfg(3, inline(body))),
    }
}

async fn run_cancellable(
    engine: &Arc<ChainEngine>,
    steps: Vec<SubActionStep>,
) -> (ChainRun, CancelSignal) {
    let cancel = CancelSignal::new();
    let run = engine
        .run_sequential(&steps, &ArgStack::new(), EventId::new(), &cancel)
        .await;
    (run, cancel)
}

fn top_level_outcome(run: &ChainRun) -> &SubActionOutcome {
    &run.telemetry
        .iter()
        .find(|telemetry| !telemetry.is_nested())
        .unwrap()
        .outcome
}

mod if_then_else {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::then_branch("1 == 1", "then", "then_hit")]
    #[case::else_branch("1 == 2", "else", "else_hit")]
    #[tokio::test]
    async fn runs_taken_branch(
        #[case] condition: &str,
        #[case] branch: &str,
        #[case] marker: &str,
    ) {
        let cfg = if_cfg(
            condition,
            inline(vec![chain_step(
                "core.args.set",
                args_set("marker", "then_hit"),
            )]),
            inline(vec![chain_step(
                "core.args.set",
                args_set("marker", "else_hit"),
            )]),
        );

        let run = run_top(&engine(), vec![step("core.logic.if_then_else", cfg)]).await;

        assert_eq!(
            (
                run.signal,
                run.arg_stack.get("marker"),
                run.arg_stack.get("branch.taken")
            ),
            (
                ChainSignal::Completed,
                Some(&text(marker)),
                Some(&text(branch))
            )
        );
    }

    #[tokio::test]
    async fn non_array_branch_fails_without_taking_branch() {
        let eng = engine();
        let cfg = if_cfg("1 == 1", Variant::Int(7), inline(vec![]));
        let run = run_top(&eng, vec![step("core.logic.if_then_else", cfg)]).await;

        assert!(
            matches!(&run.signal, ChainSignal::Error(m) if forge_test_support::rejected_field(m) == Some("then_chain")),
            "{:?}",
            run.signal
        );
        assert!(run.arg_stack.get("branch.taken").is_none());
    }

    #[tokio::test]
    async fn undefined_variable_falls_to_else_when_treated_as_false() {
        let eng = engine();
        let cfg = marker_branches("%missing% > 5");
        let run = run_top(&eng, vec![step("core.logic.if_then_else", cfg)]).await;

        assert_eq!(run.signal, ChainSignal::Completed);
        assert_eq!(run.arg_stack.get("marker"), Some(&text("ELSE")));
    }

    #[tokio::test]
    async fn undefined_variable_fails_when_not_treated_as_false() {
        let eng = engine();
        let mut cfg = marker_branches("%missing% > 5");
        cfg.insert("treat_undefined_as_false".to_owned(), Variant::Bool(false));
        let run = run_top(&eng, vec![step("core.logic.if_then_else", cfg)]).await;

        let ChainSignal::Error(reason) = &run.signal else {
            panic!(
                "an unresolved variable must fail the chain, got {:?}",
                run.signal
            );
        };
        let reason = message_of(reason);
        assert_eq!(code_of(reason), "core.condition_failed");
        assert!(
            detail_of(reason).is_some_and(|d| d.contains("missing")),
            "{reason:?}"
        );
    }

    #[tokio::test]
    async fn syntax_error_fails_when_undefined_treated_as_false() {
        let run = run_top(
            &engine(),
            vec![step("core.logic.if_then_else", marker_branches("1 +"))],
        )
        .await;

        let ChainSignal::Error(reason) = &run.signal else {
            panic!("must fail the step, got {:?}", run.signal);
        };
        assert_eq!(code_of(message_of(reason)), "core.condition_failed");
        assert!(run.arg_stack.get("marker").is_none());
    }

    #[tokio::test]
    async fn argument_text_cannot_pick_branch() {
        let cfg = marker_branches(r#""%message%" == "!secret""#);

        let run = run_with(
            &engine(),
            vec![step("core.logic.if_then_else", cfg)],
            &[("message", INJECTION)],
        )
        .await;

        assert_eq!(
            (run.signal, run.arg_stack.get("marker")),
            (ChainSignal::Completed, Some(&text("ELSE")))
        );
    }
}

mod count_loop {
    use super::*;

    #[tokio::test]
    async fn runs_body_each_iteration_threading_index() {
        let eng = engine();
        let body = inline(vec![chain_step(
            "core.args.set",
            args_set("last_index", "%loop.index%"),
        )]);
        let run = run_top(&eng, vec![step("core.logic.loop", loop_cfg(3, body))]).await;

        assert_eq!(run.signal, ChainSignal::Completed);
        assert_eq!(
            run.arg_stack.get("loop.iterations_completed"),
            Some(&Variant::Int(3)),
        );
        assert_eq!(run.arg_stack.get("last_index"), Some(&Variant::Int(2)));
    }
}

mod while_loop {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn argument_text_cannot_keep_loop_running() {
        let eng = engine();
        let run = run_with(
            &eng,
            vec![step(
                "core.logic.loop",
                while_cfg(r#""%message%" == "go""#, 5),
            )],
            &[("message", INJECTION)],
        )
        .await;

        assert_eq!(run.signal, ChainSignal::Completed);
        assert_eq!(
            run.arg_stack.get("loop.iterations_completed"),
            Some(&Variant::Int(0)),
        );
    }

    #[rstest]
    #[case::syntax_error("1 +")]
    #[case::undefined_variable("%missing% > 5")]
    #[tokio::test]
    async fn condition_error_fails_step(#[case] condition: &str) {
        let run = run_top(
            &engine(),
            vec![step("core.logic.loop", while_cfg(condition, 5))],
        )
        .await;

        let ChainSignal::Error(reason) = &run.signal else {
            panic!("must fail the loop, got {:?}", run.signal);
        };
        assert_eq!(code_of(message_of(reason)), "core.condition_failed");
    }
}

mod step_condition {
    use super::*;

    #[tokio::test]
    async fn argument_text_cannot_force_step_to_run() {
        let eng = engine();
        let mut guarded = step("core.args.set", args_set("marker", "RAN"));
        guarded.condition = Some(r#""%message%" == "!secret""#.to_owned());
        let run = run_with(&eng, vec![guarded], &[("message", INJECTION)]).await;

        assert_eq!(run.signal, ChainSignal::Completed);
        assert!(run.arg_stack.get("marker").is_none(), "guarded step ran");
    }
}

mod loop_signal {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn break_stops_iterating() {
        let eng = engine();
        let body = inline(vec![chain_step(
            "core.logic.break_loop",
            SubActionConfig::new(),
        )]);
        let run = run_top(&eng, vec![step("core.logic.loop", loop_cfg(5, body))]).await;

        assert_eq!(
            run.signal,
            ChainSignal::Completed,
            "break must be absorbed by the loop, not leaked to the root",
        );
        assert_eq!(run.arg_stack.get("loop.exit_reason"), Some(&text("break")));
        assert_eq!(
            run.arg_stack.get("loop.iterations_completed"),
            Some(&Variant::Int(1)),
            "break exits after the first iteration, not all five",
        );
    }

    #[tokio::test]
    async fn continue_skips_rest_of_body() {
        let eng = engine();
        let body = inline(vec![
            chain_step("core.logic.continue_loop", SubActionConfig::new()),
            chain_step("core.args.set", args_set("after_continue", "reached")),
        ]);
        let run = run_top(&eng, vec![step("core.logic.loop", loop_cfg(3, body))]).await;

        assert_eq!(run.signal, ChainSignal::Completed);
        assert_eq!(
            run.arg_stack.get("loop.iterations_completed"),
            Some(&Variant::Int(3)),
            "continue advances the loop, it does not stop it",
        );
        assert_eq!(
            run.arg_stack.get("loop.exit_reason"),
            Some(&text("completed"))
        );
        assert!(
            run.arg_stack.get("after_continue").is_none(),
            "the post-continue body step must be skipped every iteration",
        );
    }

    fn breaking_if() -> Variant {
        chain_step(
            "core.logic.if_then_else",
            if_cfg(
                "1 == 1",
                inline(vec![chain_step(
                    "core.logic.break_loop",
                    SubActionConfig::new(),
                )]),
                inline(vec![]),
            ),
        )
    }

    fn breaking_switch() -> Variant {
        chain_step(
            "core.logic.switch_case",
            switch_cfg(
                "go",
                vec![case(
                    text("go"),
                    inline(vec![chain_step(
                        "core.logic.break_loop",
                        SubActionConfig::new(),
                    )]),
                )],
                inline(vec![]),
            ),
        )
    }

    #[rstest]
    #[case::if_then_else(breaking_if())]
    #[case::switch_case(breaking_switch())]
    #[tokio::test]
    async fn break_inside_branch_reaches_enclosing_loop(#[case] branch: Variant) {
        let run = run_top(
            &engine(),
            vec![step("core.logic.loop", loop_cfg(5, inline(vec![branch])))],
        )
        .await;

        assert_eq!(
            (
                run.signal,
                run.arg_stack.get("loop.exit_reason"),
                run.arg_stack.get("loop.iterations_completed")
            ),
            (
                ChainSignal::Completed,
                Some(&text("break")),
                Some(&Variant::Int(1))
            )
        );
    }

    #[tokio::test]
    async fn stop_escapes_to_action_root() {
        let eng = engine();
        let body = inline(vec![chain_step("core.logic.stop", SubActionConfig::new())]);
        let run = run_top(&eng, vec![step("core.logic.loop", loop_cfg(5, body))]).await;

        assert!(
            matches!(run.signal, ChainSignal::Stop(_)),
            "stop must escape the loop to the root, got {:?}",
            run.signal,
        );
        assert_eq!(
            run.arg_stack.get("loop.iterations_completed"),
            Some(&Variant::Int(1)),
        );
    }

    #[tokio::test]
    async fn child_error_escapes_to_action_root() {
        let eng = engine();
        let body = inline(vec![chain_step("test.always_fail", SubActionConfig::new())]);
        let run = run_top(&eng, vec![step("core.logic.loop", loop_cfg(5, body))]).await;

        assert_eq!(
            run.signal,
            ChainSignal::Error(forge_types::VerbatimText::new("boom").into())
        );
    }

    #[tokio::test]
    async fn inner_break_stays_in_inner_loop() {
        let eng = engine();
        let inner = chain_step(
            "core.logic.loop",
            loop_cfg(
                3,
                inline(vec![chain_step(
                    "core.logic.break_loop",
                    SubActionConfig::new(),
                )]),
            ),
        );
        let run = run_top(
            &eng,
            vec![step("core.logic.loop", loop_cfg(2, inline(vec![inner])))],
        )
        .await;

        assert_eq!(run.signal, ChainSignal::Completed);
        assert_eq!(
            run.arg_stack.get("loop.iterations_completed"),
            Some(&Variant::Int(2)),
        );
        assert_eq!(
            run.arg_stack.get("loop.exit_reason"),
            Some(&text("completed"))
        );
    }
}

mod loop_exit_reason {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::stop_step(
        loop_cfg(5, inline(vec![chain_step("core.logic.stop", SubActionConfig::new())])),
        "stopped"
    )]
    #[case::failing_step(
        loop_cfg(5, inline(vec![chain_step("test.always_fail", SubActionConfig::new())])),
        "failed"
    )]
    #[case::failing_condition(while_cfg("1 +", 5), "failed")]
    #[case::cancelled_run(
        loop_cfg(
            5,
            inline(vec![
                chain_step("test.cancels_its_run", SubActionConfig::new()),
                chain_step("core.logic.stop", SubActionConfig::new()),
            ]),
        ),
        "cancelled"
    )]
    #[tokio::test]
    async fn names_early_exit(#[case] loop_config: SubActionConfig, #[case] expected: &str) {
        let run = run_top(&engine(), vec![step("core.logic.loop", loop_config)]).await;

        assert_eq!(run.arg_stack.get("loop.exit_reason"), Some(&text(expected)));
    }

    #[tokio::test]
    async fn cancelled_before_entry_exits_without_iterating() {
        let config = EngineTunables::default();
        let runner = CoreLogicLoopRunner::new(Arc::new(ConditionGate::new(&config)));
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        ctx.cancel.cancel();

        let (telemetry, produced) = runner.execute(&loop_cfg(5, inline(vec![])), &ctx).await;

        let produced = produced.unwrap();
        assert_eq!(produced.get("loop.exit_reason"), Some(&text("cancelled")));
        assert_eq!(
            produced.get("loop.iterations_completed"),
            Some(&Variant::Int(0))
        );
        assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
    }
}

mod switch_case {
    use super::*;

    #[tokio::test]
    async fn runs_first_matching_case() {
        let eng = engine();
        let cfg = switch_cfg(
            "b",
            vec![
                case(
                    text("a"),
                    inline(vec![chain_step("core.args.set", args_set("hit", "A"))]),
                ),
                case(
                    text("b"),
                    inline(vec![chain_step("core.args.set", args_set("hit", "B"))]),
                ),
                case(
                    text("b"),
                    inline(vec![chain_step("core.args.set", args_set("hit", "B2"))]),
                ),
            ],
            inline(vec![]),
        );
        let run = run_top(&eng, vec![step("core.logic.switch_case", cfg)]).await;

        assert_eq!(run.signal, ChainSignal::Completed);
        assert_eq!(
            run.arg_stack.get("hit"),
            Some(&text("B")),
            "the first matching case wins, not a later duplicate",
        );
        assert_eq!(
            run.arg_stack.get("switch.matched_case_index"),
            Some(&Variant::Int(1)),
        );
    }

    #[tokio::test]
    async fn matches_value_list_by_display_form() {
        let eng = engine();
        let cfg = switch_cfg(
            "42",
            vec![case(
                Variant::Array(vec![Variant::Int(1), Variant::Int(42)]),
                inline(vec![chain_step("core.args.set", args_set("hit", "list"))]),
            )],
            inline(vec![]),
        );
        let run = run_top(&eng, vec![step("core.logic.switch_case", cfg)]).await;

        assert_eq!(run.arg_stack.get("hit"), Some(&text("list")));
        assert_eq!(
            run.arg_stack.get("switch.matched_case_index"),
            Some(&Variant::Int(0)),
        );
    }

    #[tokio::test]
    async fn runs_default_with_index_minus_one_when_nothing_matches() {
        let eng = engine();
        let cfg = switch_cfg(
            "zzz",
            vec![case(
                text("a"),
                inline(vec![chain_step("core.args.set", args_set("hit", "A"))]),
            )],
            inline(vec![chain_step(
                "core.args.set",
                args_set("hit", "DEFAULT"),
            )]),
        );
        let run = run_top(&eng, vec![step("core.logic.switch_case", cfg)]).await;

        assert_eq!(run.signal, ChainSignal::Completed);
        assert_eq!(run.arg_stack.get("hit"), Some(&text("DEFAULT")));
        assert_eq!(
            run.arg_stack.get("switch.matched_case_index"),
            Some(&Variant::Int(-1)),
        );
    }
}

mod foreach {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn hands_items_to_body_in_order() {
        let eng = engine();
        let body = inline(vec![chain_step(
            "core.args.set",
            args_set("seen", "%seen%%loop.item%"),
        )]);
        let items = Variant::Array(vec![text("a"), text("b"), text("c")]);
        let stack = ArgStack::new()
            .set("items".to_owned(), items)
            .set("seen".to_owned(), text(""));
        let run = eng
            .run_sequential(
                &[step("core.logic.loop", foreach_cfg(body))],
                &stack,
                EventId::new(),
                &CancelSignal::new(),
            )
            .await;

        assert_eq!(run.arg_stack.get("seen"), Some(&text("abc")));
    }

    #[rstest]
    #[case::one_below_limit(FOREACH_LIMIT - 1)]
    #[case::at_limit(FOREACH_LIMIT)]
    #[tokio::test]
    async fn visits_every_item_up_to_limit(#[case] len: usize) {
        let steps = vec![step("core.logic.loop", foreach_cfg(inline(vec![])))];

        let run = run_foreach(&engine(), len, steps).await;

        assert_eq!(
            (
                run.signal,
                run.arg_stack.get("loop.iterations_completed"),
                run.arg_stack.get("loop.exit_reason"),
            ),
            (
                ChainSignal::Completed,
                Some(&Variant::Int(len as i64)),
                Some(&text("completed")),
            )
        );
    }

    #[tokio::test]
    async fn fails_one_item_past_limit() {
        let eng = engine();
        let steps = vec![step("core.logic.loop", foreach_cfg(inline(vec![])))];
        let run = run_foreach(&eng, FOREACH_LIMIT + 1, steps).await;

        assert!(
            matches!(run.signal, ChainSignal::Error(_)),
            "got {:?}",
            run.signal
        );
        assert_eq!(
            (
                run.arg_stack.get("loop.iterations_completed"),
                run.arg_stack.get("loop.exit_reason"),
            ),
            (
                Some(&Variant::Int(FOREACH_LIMIT as i64)),
                Some(&text("foreach_limit")),
            ),
        );
    }

    #[tokio::test]
    async fn limit_exit_reason_reaches_next_step_when_continuing_on_error() {
        let eng = engine();
        let mut loop_step = step("core.logic.loop", foreach_cfg(inline(vec![])));
        loop_step.continue_on_error = true;
        let steps = vec![
            loop_step,
            step("core.args.set", args_set("observed", "%loop.exit_reason%")),
        ];
        let run = run_foreach(&eng, FOREACH_LIMIT + 1, steps).await;

        assert_eq!(run.arg_stack.get("observed"), Some(&text("foreach_limit")));
    }
}

mod nested_entries {
    use super::*;
    use rstest::rstest;

    fn chain_with_unreadable_entries() -> Variant {
        let mut wrong_flag = SubActionConfig::new();
        wrong_flag.insert("kind_id".to_owned(), text("core.args.set"));
        wrong_flag.insert(
            "config".to_owned(),
            Variant::Object(args_set("skipped", "ran")),
        );
        wrong_flag.insert("enabled".to_owned(), text("yes"));
        let mut no_kind = SubActionConfig::new();
        no_kind.insert(
            "config".to_owned(),
            Variant::Object(args_set("skipped", "ran")),
        );
        inline(vec![
            chain_step("core.args.set", args_set("before", "ran")),
            Variant::Object(wrong_flag),
            text("not a step"),
            Variant::Object(no_kind),
            chain_step("core.args.set", args_set("after", "ran")),
        ])
    }

    #[rstest]
    #[case::then_branch(step(
        "core.logic.if_then_else",
        if_cfg("1 == 1", chain_with_unreadable_entries(), inline(vec![])),
    ))]
    #[case::else_branch(step(
        "core.logic.if_then_else",
        if_cfg("1 == 2", inline(vec![]), chain_with_unreadable_entries()),
    ))]
    #[case::loop_body(step("core.logic.loop", loop_cfg(1, chain_with_unreadable_entries())))]
    #[case::switch_case(step(
        "core.logic.switch_case",
        switch_cfg("a", vec![case(text("a"), chain_with_unreadable_entries())], inline(vec![])),
    ))]
    #[case::switch_default(step(
        "core.logic.switch_case",
        switch_cfg("zzz", vec![], chain_with_unreadable_entries()),
    ))]
    #[tokio::test]
    async fn unreadable_entries_are_skipped(#[case] logic: SubActionStep) {
        let run = run_top(&engine(), vec![logic]).await;

        assert_eq!(
            (
                run.signal,
                run.arg_stack.get("before"),
                run.arg_stack.get("after"),
                run.arg_stack.get("skipped"),
            ),
            (
                ChainSignal::Completed,
                Some(&text("ran")),
                Some(&text("ran")),
                None
            )
        );
    }
}

mod cancelled_child {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::if_then_else(Composite::IfThenElse)]
    #[case::switch_case(Composite::SwitchCase)]
    #[case::loop_body(Composite::Loop)]
    #[tokio::test]
    async fn composite_reports_cancelled(#[case] composite: Composite) {
        let after = step("core.args.set", args_set("after", "yes"));

        let (run, cancel) = run_cancellable(
            &engine(),
            vec![cancelled_child(composite, vec![marker("inner")]), after],
        )
        .await;

        assert!(cancel.is_cancelled());
        assert!(
            matches!(top_level_outcome(&run), SubActionOutcome::Failed(m) if m.code_or_text() == CANCELLED_CODE),
            "got {:?}",
            top_level_outcome(&run)
        );
        assert_eq!(run.arg_stack.get("inner"), None);
        assert_eq!(run.arg_stack.get("after"), None);
    }

    #[rstest]
    #[case::if_then_else(Composite::IfThenElse)]
    #[case::switch_case(Composite::SwitchCase)]
    #[case::loop_body(Composite::Loop)]
    #[tokio::test]
    async fn continue_on_error_cannot_carry_run_onward(#[case] composite: Composite) {
        let lenient = SubActionStep {
            continue_on_error: true,
            ..cancelled_child(composite, vec![marker("inner")])
        };
        let after = step("core.args.set", args_set("after", "yes"));

        let (run, _cancel) = run_cancellable(&engine(), vec![lenient, after]).await;

        assert!(
            matches!(run.signal, ChainSignal::Aborted),
            "got {:?}",
            run.signal
        );
        assert_eq!(run.arg_stack.get("after"), None);
    }

    #[rstest]
    #[case::if_then_else(Composite::IfThenElse)]
    #[case::switch_case(Composite::SwitchCase)]
    #[tokio::test]
    async fn cancel_as_last_branch_step_stops_later_steps(#[case] composite: Composite) {
        let after = step("core.args.set", args_set("after", "yes"));

        let (run, _cancel) = run_cancellable(
            &engine(),
            vec![cancelled_child(composite, Vec::new()), after],
        )
        .await;

        assert!(
            matches!(run.signal, ChainSignal::Aborted),
            "got {:?}",
            run.signal
        );
        assert_eq!(run.arg_stack.get("after"), None);
    }

    #[tokio::test]
    async fn loop_cancelled_between_iterations_counts_finished_iteration() {
        let looped = step("core.logic.loop", loop_cfg(5, inline(vec![cancels()])));

        let (run, _cancel) = run_cancellable(&engine(), vec![looped]).await;

        assert_eq!(
            run.arg_stack.get("loop.iterations_completed"),
            Some(&Variant::Int(1))
        );
    }

    #[tokio::test]
    async fn loop_cancelled_between_iterations_reports_cancelled() {
        let looped = step("core.logic.loop", loop_cfg(5, inline(vec![cancels()])));

        let (run, _cancel) = run_cancellable(&engine(), vec![looped]).await;

        assert_eq!(
            run.arg_stack.get("loop.exit_reason"),
            Some(&text("cancelled"))
        );
        assert!(
            matches!(top_level_outcome(&run), SubActionOutcome::Failed(m) if m.code_or_text() == CANCELLED_CODE),
            "got {:?}",
            top_level_outcome(&run)
        );
    }

    #[tokio::test]
    async fn interrupted_loop_body_is_not_finished_iteration() {
        let eng = engine();
        let body = inline(vec![cancels(), marker("inner")]);
        let looped = step("core.logic.loop", loop_cfg(5, body));

        let (run, _cancel) = run_cancellable(&eng, vec![looped]).await;

        assert_eq!(
            run.arg_stack.get("loop.exit_reason"),
            Some(&text("cancelled"))
        );
        assert_eq!(
            run.arg_stack.get("loop.iterations_completed"),
            Some(&Variant::Int(0))
        );
    }
}
