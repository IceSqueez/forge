#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_engine::{EngineError, ExecutionRequest, MIN_LATE_TOLERANCE};
use forge_events::test_support::NullPublisher;
use forge_registry::{FormField, RunContext, SubActionRunner, UnitAmountBounds, effective_config};
use forge_steps::{CANCEL_SCHEDULED_KIND_ID, SCHEDULE_ACTION_KIND_ID};
use forge_storage::{MissedRunPolicy, ScheduledRun};
use forge_test_support::{FixedClock, fixed_now};
use forge_types::{
    Action, ActionId, ArgStack, EventId, ExecutionContext, QueueId, SubActionConfig,
    SubActionOutcome, SubActionStep, Variant,
};
use rstest::rstest;
use tokio::time::timeout;

use crate::core_steps_rig::{CoreStepsRig, HANG_GUARD, queue};

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn step(kind_id: &str, config: SubActionConfig) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config,
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn failed_on(outcome: &SubActionOutcome, key: &str) -> bool {
    matches!(outcome, SubActionOutcome::Failed(reason) if forge_test_support::rejected_field(reason) == Some(key))
}

fn field_problem_code(outcome: &SubActionOutcome) -> Option<String> {
    match outcome {
        SubActionOutcome::Failed(reason) => {
            forge_test_support::nested_problem(reason).map(|problem| problem.code().to_string())
        }
        _ => None,
    }
}

fn failure_detail(outcome: &SubActionOutcome) -> Option<String> {
    match outcome {
        SubActionOutcome::Failed(forge_types::UserText::Message(message)) => {
            message.detail().map(|detail| detail.as_str().to_owned())
        }
        _ => None,
    }
}

fn delay(amount: i64, unit: &str) -> Vec<(&'static str, Variant)> {
    vec![
        ("delay_amount", Variant::Int(amount)),
        ("delay_unit", text(unit)),
    ]
}

fn due_at(value: Variant) -> Vec<(&'static str, Variant)> {
    vec![("use_due_at", Variant::Bool(true)), ("due_at", value)]
}

struct Harness {
    rig: CoreStepsRig,
    queue_id: QueueId,
}

impl Harness {
    async fn new() -> Self {
        let queue_id = QueueId::new();
        let rig =
            CoreStepsRig::start_with_clock(vec![queue(queue_id, 8)], Arc::new(FixedClock)).await;
        Self { rig, queue_id }
    }

    async fn action(&self, concurrent: bool, sub_actions: Vec<SubActionStep>) -> Action {
        let action = Action {
            concurrent,
            ..forge_test_support::sequential_action(
                ActionId::new(),
                "scheduling",
                self.queue_id,
                sub_actions,
            )
        };
        self.rig.dp.action_repo().save(&action).await.unwrap();
        action
    }

    async fn target(&self) -> ActionId {
        self.action(false, Vec::new()).await.id
    }

    fn config(runner: &dyn SubActionRunner, pairs: &[(&str, Variant)]) -> SubActionConfig {
        let overrides: SubActionConfig = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect();
        effective_config(&runner.default_config(), &overrides)
    }

    async fn schedule(
        &self,
        stack: &ArgStack,
        pairs: &[(&str, Variant)],
    ) -> (SubActionOutcome, Option<ArgStack>) {
        let runner = self.rig.step(SCHEDULE_ACTION_KIND_ID);
        let ctx = RunContext::leaf(stack, 0, EventId::new(), &NullPublisher);
        let (telemetry, produced) = runner.execute(&Self::config(runner, pairs), &ctx).await;
        (telemetry.outcome, produced)
    }

    async fn schedule_for(
        &self,
        target: ActionId,
        pairs: &[(&str, Variant)],
    ) -> (SubActionOutcome, Option<ArgStack>) {
        let mut pairs = pairs.to_vec();
        pairs.push(("action_id", text(&target.to_string())));
        self.schedule(&ArgStack::new(), &pairs).await
    }

    async fn placed_run(
        &self,
        stack: &ArgStack,
        target: ActionId,
        pairs: &[(&str, Variant)],
    ) -> ScheduledRun {
        let mut pairs = pairs.to_vec();
        pairs.push(("action_id", text(&target.to_string())));
        let (outcome, produced) = self.schedule(stack, &pairs).await;
        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        let id = produced
            .and_then(|stack| stack.get("schedule.id").and_then(Variant::as_int))
            .expect("the step reports the scheduled run id");
        self.pending()
            .await
            .into_iter()
            .find(|run| run.id.get() == id)
            .expect("the reported run is pending")
    }

    async fn pending(&self) -> Vec<ScheduledRun> {
        self.rig
            .dp
            .scheduled_run_repo()
            .list_pending()
            .await
            .unwrap()
    }

    async fn cancel(&self, stack: &ArgStack, key: &str) -> (SubActionOutcome, Option<Variant>) {
        let runner = self.rig.step(CANCEL_SCHEDULED_KIND_ID);
        let ctx = RunContext::leaf(stack, 0, EventId::new(), &NullPublisher);
        let (telemetry, produced) = runner
            .execute(&Self::config(runner, &[("key", text(key))]), &ctx)
            .await;
        let cancelled = produced.and_then(|stack| stack.get("schedule.cancelled").cloned());
        (telemetry.outcome, cancelled)
    }

    async fn recorded_run(&self, action: ActionId) -> ExecutionContext {
        let history = self.rig.dp.history_repo();
        timeout(HANG_GUARD, async {
            loop {
                if let Some(run) = history.recent_for_action(action, 1).await.unwrap().pop() {
                    return run;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("no run was recorded")
    }
}

mod schedule_step {
    use super::*;

    mod delay {
        use super::*;

        #[derive(Clone, Copy, Debug)]
        enum Edge {
            BelowMin,
            Min,
            Max,
            AboveMax,
        }

        fn delay_bounds(runner: &dyn SubActionRunner) -> UnitAmountBounds {
            runner
                .config_fields()
                .into_iter()
                .find_map(|field| match field {
                    FormField::UnitAmount {
                        key: "delay_amount",
                        unit_key: "delay_unit",
                        bounds,
                        ..
                    } => Some(bounds),
                    _ => None,
                })
                .expect("the schedule step offers the delay as an amount with a unit")
        }

        fn amount_at(harness: &Harness, unit: &str, edge: Edge) -> i64 {
            let range = delay_bounds(harness.rig.step(SCHEDULE_ACTION_KIND_ID)).range_for(unit);
            match edge {
                Edge::BelowMin => *range.start() - 1,
                Edge::Min => *range.start(),
                Edge::Max => *range.end(),
                Edge::AboveMax => *range.end() + 1,
            }
        }

        #[rstest]
        #[case::minutes(1, "minutes", MINUTE)]
        #[case::hours(3, "hours", 3 * HOUR)]
        #[case::days(2, "days", 2 * DAY)]
        #[tokio::test]
        async fn places_run_after_delay_in_its_unit(
            #[case] amount: i64,
            #[case] unit: &str,
            #[case] expected: Duration,
        ) {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let run = harness
                .placed_run(&ArgStack::new(), target, &delay(amount, unit))
                .await;

            assert_eq!(run.spec.due_at, fixed_now() + expected);
        }

        #[rstest]
        #[tokio::test]
        async fn accepts_amount_at_form_bound(
            #[values("minutes", "hours", "days")] unit: &str,
            #[values(Edge::Min, Edge::Max)] edge: Edge,
        ) {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (outcome, _) = harness
                .schedule_for(target, &delay(amount_at(&harness, unit, edge), unit))
                .await;

            assert_eq!(outcome, SubActionOutcome::Success);
        }

        #[rstest]
        #[tokio::test]
        async fn refuses_amount_past_form_bound_naming_it(
            #[values("minutes", "hours", "days")] unit: &str,
            #[values(Edge::BelowMin, Edge::AboveMax)] edge: Edge,
        ) {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (outcome, _) = harness
                .schedule_for(target, &delay(amount_at(&harness, unit, edge), unit))
                .await;

            assert!(failed_on(&outcome, "delay_amount"), "{outcome:?}");
        }

        #[rstest]
        #[case::negative(-5)]
        #[case::overflowing(i64::MAX)]
        #[tokio::test]
        async fn refuses_out_of_range_amount_naming_it(#[case] days: i64) {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (outcome, _) = harness.schedule_for(target, &delay(days, "days")).await;

            assert!(failed_on(&outcome, "delay_amount"), "{outcome:?}");
        }

        #[tokio::test]
        async fn unknown_unit_fails_naming_it_without_placing_run() {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (outcome, _) = harness.schedule_for(target, &delay(4, "weeks")).await;

            assert_eq!(
                (
                    failed_on(&outcome, "delay_unit"),
                    harness.pending().await.len()
                ),
                (true, 0),
                "{outcome:?}"
            );
        }
    }

    mod due_at {
        use super::*;

        #[tokio::test]
        async fn resolves_due_time_from_template() {
            let harness = Harness::new().await;
            let target = harness.target().await;
            let due = fixed_now() + HOUR;
            let stack = ArgStack::new().set("deadline".to_owned(), Variant::Datetime(due));

            let run = harness
                .placed_run(&stack, target, &due_at(text("%deadline%")))
                .await;

            assert_eq!(run.spec.due_at, due);
        }

        #[tokio::test]
        async fn unreadable_due_time_fails_naming_it() {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (outcome, produced) = harness
                .schedule_for(target, &due_at(text("next tuesday")))
                .await;

            assert_eq!(
                (failed_on(&outcome, "due_at"), produced.is_none()),
                (true, true),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn scheduler_refusal_fails_with_its_reason() {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (outcome, _) = harness
                .schedule_for(target, &due_at(Variant::Datetime(fixed_now() - DAY)))
                .await;

            assert_eq!(
                (
                    forge_test_support::code_of(forge_test_support::failure_message(&outcome)),
                    failure_detail(&outcome)
                ),
                (
                    "core.schedule_failed".to_owned(),
                    Some(EngineError::DueTooSoon.to_string())
                )
            );
        }
    }

    mod outputs {
        use super::*;

        #[tokio::test]
        async fn describe_placed_run() {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (_, produced) = harness.schedule_for(target, &delay(5, "minutes")).await;

            let produced = produced.expect("the step produced its outputs");
            let pending = harness.pending().await;
            assert_eq!(
                (
                    produced.get("schedule.due_at").cloned(),
                    produced.get("schedule.id").cloned()
                ),
                (
                    Some(Variant::Datetime(fixed_now() + 5 * MINUTE)),
                    Some(Variant::Int(pending[0].id.get()))
                )
            );
        }

        #[tokio::test]
        async fn land_under_custom_variable_names() {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (_, produced) = harness
                .schedule_for(
                    target,
                    &[
                        ("due_at_into_var", text("%reminder_at%")),
                        ("id_into_var", text("reminder_id")),
                    ],
                )
                .await;

            let produced = produced.expect("the step produced its outputs");
            let names = [
                "reminder_at",
                "reminder_id",
                "schedule.due_at",
                "schedule.id",
            ]
            .map(|name| produced.get(name).is_some());
            assert_eq!(names, [true, true, false, false]);
        }
    }

    mod action_id {
        use super::*;

        #[rstest]
        #[case::empty("", "config.required")]
        #[case::unparseable("not-an-action", "config.unknown_entry")]
        #[tokio::test]
        async fn invalid_id_fails_naming_it_without_placing_run(
            #[case] action_id: &str,
            #[case] problem: &str,
        ) {
            let harness = Harness::new().await;

            let (outcome, _) = harness
                .schedule(&ArgStack::new(), &[("action_id", text(action_id))])
                .await;

            assert_eq!(
                (
                    failed_on(&outcome, "action_id"),
                    field_problem_code(&outcome),
                    harness.pending().await.len()
                ),
                (true, Some(problem.to_owned()), 0),
                "{outcome:?}"
            );
        }
    }

    mod key {
        use super::*;

        #[tokio::test]
        async fn interpolates_variables() {
            let harness = Harness::new().await;
            let target = harness.target().await;
            let stack = ArgStack::new().set("user".to_owned(), text("alice"));

            let run = harness
                .placed_run(&stack, target, &[("key", text("vip:%user%"))])
                .await;

            assert_eq!(run.spec.key, Some("vip:alice".to_owned()));
        }
    }

    mod inherit_args {
        use super::*;

        #[rstest]
        #[case::default_on(None, true)]
        #[case::on(Some(true), true)]
        #[case::off(Some(false), false)]
        #[tokio::test]
        async fn captures_current_variables_only_when_on(
            #[case] inherit: Option<bool>,
            #[case] captured: bool,
        ) {
            let harness = Harness::new().await;
            let target = harness.target().await;
            let stack = ArgStack::new().set("user".to_owned(), text("alice"));
            let pairs: Vec<_> = inherit
                .map(|on| ("inherit_args", Variant::Bool(on)))
                .into_iter()
                .collect();

            let run = harness.placed_run(&stack, target, &pairs).await;

            let expected = if captured {
                stack.snapshot()
            } else {
                BTreeMap::new()
            };
            assert_eq!(run.spec.args, expected);
        }
    }

    mod missed_policy {
        use super::*;

        fn minimum_minutes() -> i64 {
            i64::try_from(MIN_LATE_TOLERANCE.as_secs() / 60).unwrap()
        }

        #[rstest]
        #[case::default_runs_late(vec![], MissedRunPolicy::RunLateOnce)]
        #[case::skip_off_ignores_tolerance(
            vec![("skip_if_late", Variant::Bool(false)), ("late_tolerance_minutes", Variant::Int(90))],
            MissedRunPolicy::RunLateOnce
        )]
        #[case::unknown_policy_key_ignored(
            vec![("missed_policy", text("skip if late")), ("late_tolerance_minutes", Variant::Int(90))],
            MissedRunPolicy::RunLateOnce
        )]
        #[case::skip_on_with_tolerance(
            vec![("skip_if_late", Variant::Bool(true)), ("late_tolerance_minutes", Variant::Int(90))],
            MissedRunPolicy::SkipIfLateBy(90 * MINUTE)
        )]
        #[tokio::test]
        async fn follows_skip_toggle(
            #[case] pairs: Vec<(&'static str, Variant)>,
            #[case] expected: MissedRunPolicy,
        ) {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let run = harness.placed_run(&ArgStack::new(), target, &pairs).await;

            assert_eq!(run.spec.missed_run_policy, expected);
        }

        #[tokio::test]
        async fn accepts_tolerance_at_minimum() {
            let harness = Harness::new().await;
            let target = harness.target().await;
            let pairs = [
                ("skip_if_late", Variant::Bool(true)),
                ("late_tolerance_minutes", Variant::Int(minimum_minutes())),
            ];

            let run = harness.placed_run(&ArgStack::new(), target, &pairs).await;

            assert_eq!(
                run.spec.missed_run_policy,
                MissedRunPolicy::SkipIfLateBy(MIN_LATE_TOLERANCE)
            );
        }

        #[tokio::test]
        async fn refuses_tolerance_one_below_minimum_naming_it() {
            let harness = Harness::new().await;
            let target = harness.target().await;

            let (outcome, _) = harness
                .schedule_for(
                    target,
                    &[
                        ("skip_if_late", Variant::Bool(true)),
                        (
                            "late_tolerance_minutes",
                            Variant::Int(minimum_minutes() - 1),
                        ),
                    ],
                )
                .await;

            assert!(failed_on(&outcome, "late_tolerance_minutes"), "{outcome:?}");
        }
    }

    mod origin {
        use super::*;

        type Origin = (Option<ActionId>, Option<String>, Option<EventId>);

        fn origins(runs: &[ScheduledRun]) -> Vec<Origin> {
            runs.iter()
                .map(|run| {
                    (
                        run.spec.scheduled_by_action,
                        run.spec.scheduled_by_run.map(|run| run.to_string()),
                        run.spec.trigger_event_id,
                    )
                })
                .collect()
        }

        fn schedule_step(target: ActionId) -> SubActionStep {
            let config =
                SubActionConfig::from([("action_id".to_owned(), text(&target.to_string()))]);
            step(SCHEDULE_ACTION_KIND_ID, config)
        }

        async fn run_through_engine(harness: &Harness, action: &Action) -> (EventId, EventId) {
            let mut events = harness.rig.bus.subscribe();
            let trigger = EventId::new();
            harness
                .rig
                .engine
                .dispatch(ExecutionRequest {
                    action_id: action.id,
                    trigger_event_id: trigger,
                    trigger_kind: None,
                    manual_test: false,
                    initial_args: ArgStack::new(),
                })
                .await
                .unwrap();
            let context = harness.recorded_run(action.id).await;
            assert!(
                context
                    .telemetry
                    .iter()
                    .all(|step| !matches!(step.outcome, SubActionOutcome::Failed(_))),
                "{:?}",
                context.telemetry
            );
            let mut start = None;
            while let Ok(Some(event)) = events.try_recv() {
                if event.kind == "action.start"
                    && event.payload["action_id"].as_str() == Some(action.id.to_string().as_str())
                {
                    start = Some(event.id);
                }
            }
            (trigger, start.expect("the run published action.start"))
        }

        #[rstest]
        #[case::sequential(false)]
        #[case::concurrent(true)]
        #[tokio::test]
        async fn records_scheduling_run_as_origin(#[case] concurrent: bool) {
            let harness = Harness::new().await;
            let target = harness.target().await;
            let scheduling = harness
                .action(concurrent, vec![schedule_step(target)])
                .await;

            let (trigger, start) = run_through_engine(&harness, &scheduling).await;

            assert_eq!(
                origins(&harness.pending().await),
                vec![(Some(scheduling.id), Some(start.to_string()), Some(trigger))]
            );
        }

        #[tokio::test]
        async fn names_outer_run_when_scheduled_inside_run_action_child() {
            let harness = Harness::new().await;
            let target = harness.target().await;
            let child = harness.action(false, vec![schedule_step(target)]).await;
            let run_child =
                SubActionConfig::from([("action_id".to_owned(), text(&child.id.to_string()))]);
            let outer = harness
                .action(false, vec![step("core.action.run", run_child)])
                .await;

            let (trigger, start) = run_through_engine(&harness, &outer).await;

            assert_eq!(
                origins(&harness.pending().await),
                vec![(Some(outer.id), Some(start.to_string()), Some(trigger))]
            );
        }

        #[tokio::test]
        async fn quick_action_has_no_scheduling_run_but_its_step_event() {
            let harness = Harness::new().await;
            let target = harness.target().await;
            let mut events = harness.rig.bus.subscribe();

            let outcome = harness
                .rig
                .engine
                .execute_quick_action(
                    schedule_step(target),
                    forge_engine::QuickActionOrigin {
                        builtin_id: "core".to_owned(),
                        label: "Schedule".to_owned(),
                    },
                    None,
                )
                .await
                .unwrap()
                .outcome()
                .await
                .unwrap();
            assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");

            let mut step_event = None;
            while let Ok(Some(event)) = events.try_recv() {
                if event.kind == "subaction.run" {
                    step_event = Some(event.id);
                }
            }
            assert_eq!(
                origins(&harness.pending().await),
                vec![(None, None, step_event)]
            );
        }
    }
}

mod cancel_step {
    use super::*;

    #[rstest]
    #[case::interpolated_key("vip:%user%", true)]
    #[case::padded_key("  vip:bob  ", true)]
    #[case::differently_cased_key("VIP:bob", false)]
    #[case::unknown_key("vip:carol", false)]
    #[tokio::test]
    async fn reports_whether_pending_run_held_exact_key(
        #[case] key: &str,
        #[case] cancelled: bool,
    ) {
        let harness = Harness::new().await;
        let target = harness.target().await;
        for held in ["vip:alice", "vip:bob"] {
            harness
                .placed_run(&ArgStack::new(), target, &[("key", text(held))])
                .await;
        }
        let stack = ArgStack::new().set("user".to_owned(), text("alice"));

        let (_, reported) = harness.cancel(&stack, key).await;

        assert_eq!(reported, Some(Variant::Bool(cancelled)));
    }

    #[tokio::test]
    async fn reports_false_for_key_already_cancelled() {
        let harness = Harness::new().await;
        let target = harness.target().await;
        harness
            .placed_run(&ArgStack::new(), target, &[("key", text("vip:bob"))])
            .await;
        harness.cancel(&ArgStack::new(), "vip:bob").await;

        let (_, reported) = harness.cancel(&ArgStack::new(), "vip:bob").await;

        assert_eq!(reported, Some(Variant::Bool(false)));
    }

    #[rstest]
    #[case::empty("")]
    #[case::spaces("  ")]
    #[tokio::test]
    async fn blank_key_fails_keeping_pending_runs(#[case] key: &str) {
        let harness = Harness::new().await;
        let target = harness.target().await;
        harness
            .placed_run(&ArgStack::new(), target, &[("key", text("vip:bob"))])
            .await;

        let (outcome, reported) = harness.cancel(&ArgStack::new(), key).await;

        assert_eq!(
            (
                failed_on(&outcome, "key"),
                reported,
                harness.pending().await.len()
            ),
            (true, None, 1),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn honours_key_after_scheduler_stops() {
        let harness = Harness::new().await;
        let target = harness.target().await;
        harness
            .placed_run(&ArgStack::new(), target, &[("key", text("kept"))])
            .await;
        harness
            .rig
            .scheduled_runs
            .clone()
            .stop(Duration::from_secs(1))
            .await;

        let (outcome, reported) = harness.cancel(&ArgStack::new(), "kept").await;

        assert_eq!(
            (outcome, reported),
            (SubActionOutcome::Success, Some(Variant::Bool(true)))
        );
    }
}
