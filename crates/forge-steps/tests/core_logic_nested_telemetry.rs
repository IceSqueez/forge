#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common::run_top;
use forge_test_support::{args_set, case, chain_step, if_cfg, inline, loop_cfg, step, switch_cfg};
use std::sync::Arc;

use async_trait::async_trait;
use forge_engine::{ChainEngine, ChainRun, ConditionGate, EngineTunables};
use forge_registry::{
    CancelSignal, ChainSignal, FormField, RegistryError, RunContext, StepCatalogEntry,
    SubActionCategory, SubActionRegistry, SubActionRunner,
};
use forge_steps::{
    CoreArgsSetRunner, CoreLogicBreakLoopRunner, CoreLogicContinueLoopRunner,
    CoreLogicIfThenElseRunner, CoreLogicLoopRunner, CoreLogicStopRunner, CoreLogicSwitchCaseRunner,
};
use forge_types::{
    ArgStack, EventId, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant,
};
use time::OffsetDateTime;

const TRIP_KIND: &str = "test.trip";
const TRIP_ITERATION: i64 = 150;

struct TripRunner;

impl StepCatalogEntry for TripRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        ""
    }
    fn summary(&self) -> &str {
        ""
    }
    fn search_text(&self) -> &str {
        ""
    }
    fn icon_name(&self) -> &str {
        ""
    }
}

#[async_trait]
impl SubActionRunner for TripRunner {
    fn id(&self) -> &str {
        TRIP_KIND
    }
    fn default_config(&self) -> SubActionConfig {
        SubActionConfig::new()
    }
    fn config_fields(&self) -> Vec<FormField> {
        Vec::new()
    }
    fn validate_config(&self, _config: &SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }
    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let tripped = ctx.arg_stack.get("loop.index") == Some(&Variant::Int(TRIP_ITERATION));
        let outcome = match config.get("on_trip") {
            Some(Variant::String(mode)) if tripped && mode == "fail" => {
                SubActionOutcome::Failed(forge_types::VerbatimText::new("boom").into())
            }
            Some(Variant::String(mode)) if tripped && mode == "cancel" => {
                ctx.cancel.cancel();
                SubActionOutcome::Success
            }
            _ => SubActionOutcome::Success,
        };
        (
            SubActionTelemetry {
                args_in: ::std::collections::BTreeMap::new(),
                produced: ::std::collections::BTreeMap::new(),
                position: forge_types::StepPosition::TopLevel(ctx.index),
                kind: TRIP_KIND.to_owned(),
                started_at: OffsetDateTime::now_utc(),
                duration_ms: 0,
                outcome,
            },
            None,
        )
    }
}

fn unhurried() -> EngineTunables {
    EngineTunables {
        condition_wall_time_ms: 30_000,
        ..EngineTunables::default()
    }
}

fn engine() -> Arc<ChainEngine> {
    engine_on(forge_bus::EventBus::new(
        Arc::new(forge_bus::NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    ))
}

fn engine_on(bus: Arc<forge_bus::EventBus>) -> Arc<ChainEngine> {
    let gate = Arc::new(ConditionGate::new(&unhurried()));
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
    reg.register(Box::new(TripRunner)).unwrap();
    Arc::new(ChainEngine::new(
        Arc::new(reg),
        bus,
        gate,
        forge_bus::DateNamesHandle::default(),
        unhurried(),
    ))
}

fn args_set_step(name: &str, value: &str) -> Variant {
    chain_step("core.args.set", args_set(name, value))
}

fn nested_paths(tel: &[SubActionTelemetry]) -> Vec<String> {
    tel.iter()
        .filter(|t| t.is_nested())
        .map(|t| t.kind.clone())
        .collect()
}

fn top_level(tel: &[SubActionTelemetry]) -> Vec<&SubActionTelemetry> {
    tel.iter().filter(|t| !t.is_nested()).collect()
}

const RECORDED_ITERATIONS: usize = forge_steps::MAX_RECORDED_ITERATIONS as usize;

fn recorded_iteration_paths(iterations: usize) -> Vec<String> {
    (0..iterations)
        .map(|n| format!("0.body#{n}/0.core.args.set"))
        .collect()
}

fn index_body() -> Variant {
    inline(vec![args_set_step("x", "%loop.index%")])
}

fn while_true_cfg(max_iterations: i64) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert("mode".to_owned(), Variant::String("while".to_owned()));
    c.insert(
        "while_condition".to_owned(),
        Variant::String("1 == 1".to_owned()),
    );
    c.insert("max_iterations".to_owned(), Variant::Int(max_iterations));
    c.insert("body".to_owned(), index_body());
    c
}

fn foreach_cfg() -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert(
        "mode".to_owned(),
        Variant::String("foreach_array".to_owned()),
    );
    c.insert(
        "array_source".to_owned(),
        Variant::String("items".to_owned()),
    );
    c.insert("body".to_owned(), index_body());
    c
}

async fn run_loop(engine: &Arc<ChainEngine>, cfg: SubActionConfig, items: usize) -> ChainRun {
    let items = (0..items as i64).map(Variant::Int).collect();
    let stack = ArgStack::new().set("items".to_owned(), Variant::Array(items));
    engine
        .run_sequential(
            &[step("core.logic.loop", cfg)],
            &stack,
            EventId::new(),
            &CancelSignal::new(),
        )
        .await
}

fn summary_rows(tel: &[SubActionTelemetry]) -> Vec<(String, bool)> {
    tel.iter()
        .filter(|t| t.is_nested() && !t.kind.contains('/'))
        .map(|t| {
            (
                t.kind.clone(),
                matches!(t.outcome, SubActionOutcome::Skipped(_)),
            )
        })
        .collect()
}

fn tripping_loop(on_trip: &str) -> SubActionConfig {
    let mut trip = SubActionConfig::new();
    trip.insert("on_trip".to_owned(), Variant::String(on_trip.to_owned()));
    loop_cfg(
        300,
        inline(vec![
            chain_step(TRIP_KIND, trip),
            args_set_step("x", "%loop.index%"),
        ]),
    )
}

mod arm_tag {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::then_branch("1 == 1", "then")]
    #[case::else_branch("1 == 2", "else")]
    #[tokio::test]
    async fn if_arm_tags_nested_step(#[case] condition: &str, #[case] arm: &str) {
        let cfg = if_cfg(
            condition,
            inline(vec![args_set_step("marker", "T")]),
            inline(vec![args_set_step("marker", "E")]),
        );

        let run = run_top(&engine(), vec![step("core.logic.if_then_else", cfg)]).await;

        assert_eq!(
            nested_paths(&run.telemetry),
            vec![format!("0.{arm}/0.core.args.set")]
        );
    }

    #[rstest]
    #[case::matched_case("a", "case0")]
    #[case::default_arm("zzz", "default")]
    #[tokio::test]
    async fn switch_arm_tags_nested_step(#[case] selector: &str, #[case] arm: &str) {
        let cfg = switch_cfg(
            selector,
            vec![case(
                Variant::String("a".to_owned()),
                inline(vec![args_set_step("hit", "X")]),
            )],
            inline(vec![args_set_step("hit", "D")]),
        );

        let run = run_top(&engine(), vec![step("core.logic.switch_case", cfg)]).await;

        assert_eq!(
            nested_paths(&run.telemetry),
            vec![format!("0.{arm}/0.core.args.set")]
        );
    }

    #[tokio::test]
    async fn loop_iteration_tags_body_step_with_zero_based_index() {
        let eng = engine();
        let body = inline(vec![args_set_step("x", "%loop.index%")]);
        let run = run_top(&eng, vec![step("core.logic.loop", loop_cfg(2, body))]).await;

        assert_eq!(
            nested_paths(&run.telemetry),
            vec![
                "0.body#0/0.core.args.set".to_owned(),
                "0.body#1/0.core.args.set".to_owned(),
            ],
            "each iteration lifts its body step under a distinct body#N arm",
        );
    }

    #[tokio::test]
    async fn deep_nesting_accumulates_full_parent_path() {
        let eng = engine();
        let inner_loop = chain_step(
            "core.logic.loop",
            loop_cfg(1, inline(vec![args_set_step("deep", "1")])),
        );
        let cfg = if_cfg("1 == 1", inline(vec![inner_loop]), inline(vec![]));
        let run = run_top(&eng, vec![step("core.logic.if_then_else", cfg)]).await;

        let paths = nested_paths(&run.telemetry);
        assert!(
            paths.contains(&"0.then/0.core.logic.loop".to_owned()),
            "the loop step folds once under the if, got {paths:?}",
        );
        assert!(
            paths.contains(&"0.then/0.body#0/0.core.args.set".to_owned()),
            "the loop body step keeps its body#0 trail with the if path prepended, got {paths:?}",
        );
    }
}

mod top_level_rows {
    use super::*;

    #[tokio::test]
    async fn nested_filter_leaves_positional_steps() {
        let eng = engine();
        let branch = inline(vec![args_set_step("a", "1"), args_set_step("b", "2")]);
        let steps = vec![
            step("core.args.set", args_set("top", "0")),
            step(
                "core.logic.if_then_else",
                if_cfg("1 == 1", branch, inline(vec![])),
            ),
        ];
        let run = run_top(&eng, steps).await;

        let top = top_level(&run.telemetry);
        assert_eq!(
            top.len(),
            2,
            "only the two positional top-level steps survive"
        );
        assert_eq!(top[0].position.top_level(), Some(0));
        assert_eq!(top[0].kind, "core.args.set");
        assert_eq!(top[1].position.top_level(), Some(1));
        assert_eq!(top[1].kind, "core.logic.if_then_else");
        assert_eq!(
            nested_paths(&run.telemetry).len(),
            2,
            "both branch steps stay as nested rows"
        );
    }

    #[tokio::test]
    async fn empty_branch_leaves_only_composite_row() {
        let eng = engine();
        let cfg = if_cfg("1 == 1", inline(vec![]), inline(vec![]));
        let run = run_top(&eng, vec![step("core.logic.if_then_else", cfg)]).await;

        assert!(
            nested_paths(&run.telemetry).is_empty(),
            "an empty branch lifts nothing",
        );
        let top = top_level(&run.telemetry);
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].kind, "core.logic.if_then_else");
    }
}

mod run_event {
    use super::*;
    use rstest::rstest;

    fn hit_body() -> Variant {
        inline(vec![args_set_step("hit", "X")])
    }

    #[rstest]
    #[case::if_then_else("core.logic.if_then_else", if_cfg("1 == 1", hit_body(), inline(vec![])))]
    #[case::loop_body("core.logic.loop", loop_cfg(1, hit_body()))]
    #[case::switch_case(
        "core.logic.switch_case",
        switch_cfg("a", vec![case(Variant::String("a".to_owned()), hit_body())], inline(vec![]))
    )]
    #[tokio::test]
    async fn composite_body_runs_under_composite_run_event(
        #[case] kind: &str,
        #[case] cfg: SubActionConfig,
    ) {
        let bus = forge_bus::EventBus::new(
            Arc::new(forge_bus::NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );

        run_top(&engine_on(Arc::clone(&bus)), vec![step(kind, cfg)]).await;

        let runs: Vec<(String, EventId, Option<EventId>)> = bus
            .recent(usize::MAX)
            .into_iter()
            .filter(|event| event.kind == "subaction.run")
            .map(|event| {
                (
                    event.payload["kind"].as_str().unwrap().to_owned(),
                    event.id,
                    event.caused_by,
                )
            })
            .collect();
        let container = runs.iter().find(|(k, ..)| k == kind).unwrap().1;
        let nested: Vec<Option<EventId>> = runs
            .iter()
            .filter(|(k, ..)| k == "core.args.set")
            .map(|(.., caused_by)| *caused_by)
            .collect();
        assert_eq!(nested, vec![Some(container)]);
    }
}

mod iteration_summary {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn absent_at_exactly_recorded_iterations() {
        let eng = engine();
        let run = run_loop(&eng, loop_cfg(RECORDED_ITERATIONS as i64, index_body()), 0).await;

        assert_eq!(
            nested_paths(&run.telemetry),
            recorded_iteration_paths(RECORDED_ITERATIONS)
        );
    }

    #[rstest]
    #[case::count_one_past(loop_cfg(101, index_body()), 0, 100)]
    #[case::count_far_past(loop_cfg(250, index_body()), 0, 249)]
    #[case::while_one_past(while_true_cfg(101), 0, 100)]
    #[case::foreach_one_past(foreach_cfg(), 101, 100)]
    #[tokio::test]
    async fn collapses_extra_iterations_into_one_skipped_row(
        #[case] cfg: SubActionConfig,
        #[case] items: usize,
        #[case] last: usize,
    ) {
        let run = run_loop(&engine(), cfg, items).await;

        let mut expected = recorded_iteration_paths(RECORDED_ITERATIONS);
        expected.push(format!("0.body#100-{last}"));
        assert_eq!(nested_paths(&run.telemetry), expected);
        assert_eq!(
            summary_rows(&run.telemetry),
            vec![(format!("0.body#100-{last}"), true)]
        );
    }

    #[tokio::test]
    async fn failure_past_recorded_iterations_ends_at_failing_iteration() {
        let eng = engine();
        let run = run_loop(&eng, tripping_loop("fail"), 0).await;

        assert_eq!(
            (summary_rows(&run.telemetry), run.signal),
            (
                vec![(format!("0.body#100-{TRIP_ITERATION}"), true)],
                ChainSignal::Error(forge_types::VerbatimText::new("boom").into())
            )
        );
    }

    #[tokio::test]
    async fn cancel_past_recorded_iterations_ends_at_aborted_iteration() {
        let eng = engine();
        let run = run_loop(&eng, tripping_loop("cancel"), 0).await;

        assert_eq!(
            summary_rows(&run.telemetry),
            vec![(format!("0.body#100-{TRIP_ITERATION}"), true)]
        );
    }
}
