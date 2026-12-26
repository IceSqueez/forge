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

#[tokio::test]
async fn if_then_else_runs_the_taken_branchs_inline_chain() {
    let eng = engine();
    for (condition, branch, marker) in [
        ("1 == 1", "then", "then_hit"),
        ("1 == 2", "else", "else_hit"),
    ] {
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
        let run = run_top(&eng, vec![step("core.logic.if_then_else", cfg)]).await;
        assert_eq!(run.signal, ChainSignal::Completed, "condition {condition}");
        assert_eq!(
            run.arg_stack.get("marker"),
            Some(&text(marker)),
            "branch body effect must land for condition {condition}",
        );
        assert_eq!(run.arg_stack.get("branch.taken"), Some(&text(branch)));
    }
}

#[tokio::test]
async fn loop_runs_its_inline_body_each_iteration_threading_the_index() {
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

#[tokio::test]
async fn if_branch_with_non_array_body_fails_the_step_without_taking_a_branch() {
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

#[tokio::test]
async fn if_undefined_variable_falls_to_else_when_treating_undefined_as_false() {
    let eng = engine();
    let cfg = marker_branches("%missing% > 5");
    let run = run_top(&eng, vec![step("core.logic.if_then_else", cfg)]).await;

    assert_eq!(run.signal, ChainSignal::Completed);
    assert_eq!(run.arg_stack.get("marker"), Some(&text("ELSE")));
}

#[tokio::test]
async fn if_undefined_variable_fails_when_not_treating_undefined_as_false() {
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
async fn if_non_undefined_condition_errors_fail_even_when_treating_undefined_as_false() {
    let eng = engine();
    for condition in ["1 + 1", "1 +", "let x = 0; while true { x += 1; } x > 0"] {
        let run = run_top(
            &eng,
            vec![step("core.logic.if_then_else", marker_branches(condition))],
        )
        .await;
        let ChainSignal::Error(reason) = &run.signal else {
            panic!("{condition}: must fail the step, got {:?}", run.signal);
        };
        assert_eq!(
            code_of(message_of(reason)),
            "core.condition_failed",
            "{condition}"
        );
        assert!(run.arg_stack.get("marker").is_none(), "{condition}");
    }
}

#[tokio::test]
async fn if_condition_treats_argument_text_as_a_literal() {
    for (label, condition, message, marker) in [
        (
            "if_condition_argument_text_cannot_pick_the_branch",
            r#""%message%" == "!secret""#,
            INJECTION,
            "ELSE",
        ),
        (
            "if_condition_compares_quoted_chat_text_literally",
            r#""%message%" == "he said \"hi\" C:\\temp""#,
            r#"he said "hi" C:\temp"#,
            "THEN",
        ),
    ] {
        let eng = engine();
        let cfg = marker_branches(condition);
        let run = run_with(
            &eng,
            vec![step("core.logic.if_then_else", cfg)],
            &[("message", message)],
        )
        .await;

        assert_eq!(run.signal, ChainSignal::Completed, "{label}");
        assert_eq!(run.arg_stack.get("marker"), Some(&text(marker)), "{label}");
    }
}

fn while_cfg(condition: &str, max_iterations: i64) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert("mode".to_owned(), text("while"));
    c.insert("while_condition".to_owned(), text(condition));
    c.insert("max_iterations".to_owned(), Variant::Int(max_iterations));
    c.insert("body".to_owned(), inline(vec![]));
    c
}

#[tokio::test]
async fn loop_while_argument_text_cannot_keep_the_loop_running() {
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

#[tokio::test]
async fn loop_while_condition_error_fails_the_loop_step_with_a_reason() {
    let eng = engine();
    for condition in ["1 +", "%missing% > 5"] {
        let run = run_top(&eng, vec![step("core.logic.loop", while_cfg(condition, 5))]).await;
        let ChainSignal::Error(reason) = &run.signal else {
            panic!("{condition}: must fail the loop, got {:?}", run.signal);
        };
        assert_eq!(
            code_of(message_of(reason)),
            "core.condition_failed",
            "{condition}"
        );
    }
}

#[tokio::test]
async fn step_condition_argument_text_cannot_force_the_step_to_run() {
    let eng = engine();
    let mut guarded = step("core.args.set", args_set("marker", "RAN"));
    guarded.condition = Some(r#""%message%" == "!secret""#.to_owned());
    let run = run_with(&eng, vec![guarded], &[("message", INJECTION)]).await;

    assert_eq!(run.signal, ChainSignal::Completed);
    assert!(run.arg_stack.get("marker").is_none(), "guarded step ran");
}

#[tokio::test]
async fn loop_absorbs_break_and_stops_iterating() {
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
async fn loop_absorbs_continue_and_skips_the_rest_of_the_body() {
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

#[tokio::test]
async fn if_then_else_re_propagates_break_to_the_enclosing_loop() {
    let eng = engine();
    let inner_if = chain_step(
        "core.logic.if_then_else",
        if_cfg(
            "1 == 1",
            inline(vec![chain_step(
                "core.logic.break_loop",
                SubActionConfig::new(),
            )]),
            inline(vec![]),
        ),
    );
    let run = run_top(
        &eng,
        vec![step("core.logic.loop", loop_cfg(5, inline(vec![inner_if])))],
    )
    .await;

    assert_eq!(run.signal, ChainSignal::Completed);
    assert_eq!(
        run.arg_stack.get("loop.exit_reason"),
        Some(&text("break")),
        "break raised inside the if must travel through it to the loop",
    );
    assert_eq!(
        run.arg_stack.get("loop.iterations_completed"),
        Some(&Variant::Int(1)),
    );
}

#[tokio::test]
async fn switch_case_re_propagates_break_to_the_enclosing_loop() {
    let eng = engine();
    let inner_switch = chain_step(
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
    );
    let run = run_top(
        &eng,
        vec![step(
            "core.logic.loop",
            loop_cfg(5, inline(vec![inner_switch])),
        )],
    )
    .await;

    assert_eq!(run.signal, ChainSignal::Completed);
    assert_eq!(run.arg_stack.get("loop.exit_reason"), Some(&text("break")));
    assert_eq!(
        run.arg_stack.get("loop.iterations_completed"),
        Some(&Variant::Int(1)),
    );
}

#[tokio::test]
async fn loop_names_why_it_ended_for_every_early_exit() {
    let eng = engine();
    for (loop_config, expected) in [
        (
            loop_cfg(
                5,
                inline(vec![chain_step("core.logic.stop", SubActionConfig::new())]),
            ),
            "stopped",
        ),
        (
            loop_cfg(
                5,
                inline(vec![chain_step("test.always_fail", SubActionConfig::new())]),
            ),
            "failed",
        ),
        (while_cfg("1 +", 5), "failed"),
        (
            loop_cfg(
                5,
                inline(vec![
                    chain_step("test.cancels_its_run", SubActionConfig::new()),
                    chain_step("core.logic.stop", SubActionConfig::new()),
                ]),
            ),
            "cancelled",
        ),
    ] {
        let run = run_top(&eng, vec![step("core.logic.loop", loop_config)]).await;

        assert_eq!(run.arg_stack.get("loop.exit_reason"), Some(&text(expected)));
    }
}

#[tokio::test]
async fn a_loop_entered_after_the_run_was_cancelled_exits_as_cancelled_without_iterating() {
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

#[tokio::test]
async fn stop_propagates_through_the_loop_to_the_action_root() {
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
async fn child_chain_error_propagates_through_the_loop_to_the_action_root() {
    let eng = engine();
    let body = inline(vec![chain_step("test.always_fail", SubActionConfig::new())]);
    let run = run_top(&eng, vec![step("core.logic.loop", loop_cfg(5, body))]).await;

    assert_eq!(
        run.signal,
        ChainSignal::Error(forge_types::VerbatimText::new("boom").into())
    );
}

#[tokio::test]
async fn break_in_an_inner_loop_does_not_escape_to_the_outer_loop() {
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

#[tokio::test]
async fn switch_runs_the_first_matching_cases_chain() {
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
async fn switch_matches_a_value_in_a_case_value_list_by_display_form() {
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
async fn switch_runs_default_chain_with_index_minus_one_when_no_case_matches() {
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

#[tokio::test]
async fn foreach_hands_each_array_item_to_the_body_in_order() {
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

#[tokio::test]
async fn foreach_up_to_the_iteration_limit_visits_every_item() {
    let eng = engine();
    for len in [FOREACH_LIMIT - 1, FOREACH_LIMIT] {
        let steps = vec![step("core.logic.loop", foreach_cfg(inline(vec![])))];
        let run = run_foreach(&eng, len, steps).await;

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
            ),
            "len={len}",
        );
    }
}

#[tokio::test]
async fn foreach_one_item_past_the_limit_fails_the_step_after_the_limit() {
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
async fn foreach_limit_exit_reason_reaches_the_next_step_when_the_loop_continues_on_error() {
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

#[tokio::test]
async fn logic_steps_skip_unreadable_nested_entries_and_run_the_rest_of_the_chain() {
    let eng = engine();
    let chain = || {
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
    };
    for (arm, logic) in [
        (
            "then",
            step(
                "core.logic.if_then_else",
                if_cfg("1 == 1", chain(), inline(vec![])),
            ),
        ),
        (
            "else",
            step(
                "core.logic.if_then_else",
                if_cfg("1 == 2", inline(vec![]), chain()),
            ),
        ),
        ("loop body", step("core.logic.loop", loop_cfg(1, chain()))),
        (
            "case",
            step(
                "core.logic.switch_case",
                switch_cfg("a", vec![case(text("a"), chain())], inline(vec![])),
            ),
        ),
        (
            "default",
            step("core.logic.switch_case", switch_cfg("zzz", vec![], chain())),
        ),
    ] {
        let run = run_top(&eng, vec![logic]).await;

        assert_eq!(run.signal, ChainSignal::Completed, "{arm}");
        assert_eq!(run.arg_stack.get("before"), Some(&text("ran")), "{arm}");
        assert_eq!(run.arg_stack.get("after"), Some(&text("ran")), "{arm}");
        assert!(run.arg_stack.get("skipped").is_none(), "{arm}");
    }
}

const CANCELLED_CODE: &str = "core.action_run_cancelled";

fn cancels() -> Variant {
    chain_step("test.cancels_its_run", SubActionConfig::new())
}

fn marker(name: &str) -> Variant {
    chain_step("core.args.set", args_set(name, "yes"))
}

fn cancelled_child_cases(after_cancel: Vec<Variant>) -> [(&'static str, SubActionStep); 3] {
    let mut body = vec![cancels()];
    body.extend(after_cancel);
    [
        (
            "if",
            step(
                "core.logic.if_then_else",
                if_cfg("1 == 1", inline(body.clone()), inline(vec![])),
            ),
        ),
        (
            "switch",
            step(
                "core.logic.switch_case",
                switch_cfg("zzz", vec![], inline(body.clone())),
            ),
        ),
        ("loop", step("core.logic.loop", loop_cfg(3, inline(body)))),
    ]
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

#[tokio::test]
async fn a_composite_whose_child_was_interrupted_reports_cancelled_not_success() {
    let eng = engine();
    for (label, composite) in cancelled_child_cases(vec![marker("inner")]) {
        let after = step("core.args.set", args_set("after", "yes"));

        let (run, cancel) = run_cancellable(&eng, vec![composite, after]).await;

        assert!(cancel.is_cancelled(), "{label}");
        assert!(
            matches!(top_level_outcome(&run), SubActionOutcome::Failed(m) if m.code_or_text() == CANCELLED_CODE),
            "{label}: got {:?}",
            top_level_outcome(&run)
        );
        assert_eq!(run.arg_stack.get("inner"), None, "{label}");
        assert_eq!(run.arg_stack.get("after"), None, "{label}");
    }
}

#[tokio::test]
async fn a_continue_on_error_composite_cannot_carry_a_cancelled_run_into_the_next_step() {
    let eng = engine();
    for (label, composite) in cancelled_child_cases(vec![marker("inner")]) {
        let lenient = SubActionStep {
            continue_on_error: true,
            ..composite
        };
        let after = step("core.args.set", args_set("after", "yes"));

        let (run, _cancel) = run_cancellable(&eng, vec![lenient, after]).await;

        assert!(
            matches!(run.signal, ChainSignal::Aborted),
            "{label}: got {:?}",
            run.signal
        );
        assert_eq!(run.arg_stack.get("after"), None, "{label}");
    }
}

#[tokio::test]
async fn a_cancel_as_a_branchs_last_step_still_stops_the_steps_after_the_branch() {
    let eng = engine();
    for (label, composite) in cancelled_child_cases(Vec::new())
        .into_iter()
        .filter(|(label, _)| *label != "loop")
    {
        let after = step("core.args.set", args_set("after", "yes"));

        let (run, _cancel) = run_cancellable(&eng, vec![composite, after]).await;

        assert!(
            matches!(run.signal, ChainSignal::Aborted),
            "{label}: got {:?}",
            run.signal
        );
        assert_eq!(run.arg_stack.get("after"), None, "{label}");
    }
}

#[tokio::test]
async fn a_loop_cancelled_between_iterations_counts_the_finished_one_and_reports_cancelled() {
    let eng = engine();
    let looped = step("core.logic.loop", loop_cfg(5, inline(vec![cancels()])));

    let (run, _cancel) = run_cancellable(&eng, vec![looped]).await;

    assert_eq!(
        run.arg_stack.get("loop.exit_reason"),
        Some(&text("cancelled"))
    );
    assert_eq!(
        run.arg_stack.get("loop.iterations_completed"),
        Some(&Variant::Int(1))
    );
    assert!(
        matches!(top_level_outcome(&run), SubActionOutcome::Failed(m) if m.code_or_text() == CANCELLED_CODE),
        "got {:?}",
        top_level_outcome(&run)
    );
}

#[tokio::test]
async fn a_loop_body_interrupted_mid_way_does_not_count_as_a_finished_iteration() {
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
