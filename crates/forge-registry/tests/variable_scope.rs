#![expect(clippy::expect_used, reason = "helpers outside #[test] functions")]

use forge_registry::{ActorRole, ActorSlot, CanonicalVariable};
use forge_registry::{
    FormField, ProducedVariable, ScopeLevel, ScopeOrigin, ScopedVariable, SubActionIo,
    SubActionRegistry, TriggerRegistry, TriggerVariables, variables_in_scope,
};
use forge_types::{
    Action, DeclaredVariable, ExecutionMode, SubActionConfig, SubActionStep, TriggerInstance,
    Variant, VariantKind,
};

use rstest::rstest;

use crate::fakes;
use crate::fakes::{FakeTrigger, action, encode_chain, runner, step, trigger_of};

const MAKE_TEXT: &str = "fake.make_text";
const MAKE_DATE: &str = "fake.make_date";
const FIXED: &str = "fake.fixed";
const LOOP: &str = "fake.loop";
const BRANCH: &str = "fake.branch";
const INTO_KEY: &str = "into_var";
const BODY_KEY: &str = "body";
const THEN_KEY: &str = "then";
const FIXED_OUT: &str = "fixed_out";
const LOOP_LOCAL: &str = "loop_index";
const ORDERED_TRIGGER: &str = "stub.ordered";
const NARROW_TRIGGER: &str = "stub.narrow";
const BARE_TRIGGER: &str = "stub.bare";
const STRING_STAMP_TRIGGER: &str = "stub.string_stamp";

fn producing(kind: VariantKind) -> SubActionIo {
    SubActionIo {
        produces: vec![ProducedVariable {
            output_name_key: INTO_KEY.to_owned(),
            kind: Some(kind),
            label: "Output".to_owned(),
        }],
        ..SubActionIo::default()
    }
}

fn sub_registry() -> SubActionRegistry {
    let mut reg = SubActionRegistry::new();
    for fake in [
        fakes::FakeRunner {
            io: producing(VariantKind::String),
            ..runner(MAKE_TEXT)
        },
        fakes::FakeRunner {
            io: producing(VariantKind::Datetime),
            ..runner(MAKE_DATE)
        },
        fakes::FakeRunner {
            io: SubActionIo {
                fixed_outputs: vec![FIXED_OUT.to_owned()],
                ..SubActionIo::default()
            },
            ..runner(FIXED)
        },
        fakes::FakeRunner {
            fields: vec![FormField::SubChain {
                key: BODY_KEY,
                label: BODY_KEY,
            }],
            io: SubActionIo {
                body_locals: vec![LOOP_LOCAL.to_owned()],
                ..SubActionIo::default()
            },
            ..runner(LOOP)
        },
        fakes::FakeRunner {
            fields: vec![FormField::SubChain {
                key: THEN_KEY,
                label: THEN_KEY,
            }],
            ..runner(BRANCH)
        },
    ] {
        reg.register(Box::new(fake))
            .expect("each scope fake registers under its own id");
    }
    reg
}

fn declared(name: &str, kind: VariantKind) -> DeclaredVariable {
    DeclaredVariable {
        name: name.to_owned(),
        kind,
        synthesis: None,
    }
}

fn ordered_variables() -> TriggerVariables {
    TriggerVariables::new()
        .event_specific(declared("zeta", VariantKind::String), |_| Variant::Int(0))
        .legacy(
            "user",
            CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
        )
        .event_specific(declared("alpha", VariantKind::Int), |_| Variant::Int(0))
}

fn narrow_variables() -> TriggerVariables {
    TriggerVariables::new().event_specific(declared("alpha", VariantKind::Int), |_| Variant::Int(0))
}

fn string_stamp_variables() -> TriggerVariables {
    TriggerVariables::new()
        .event_specific(declared("stamp", VariantKind::String), |_| Variant::Int(0))
}

fn trigger_registry() -> TriggerRegistry {
    let mut reg = TriggerRegistry::new();
    for (id, variables) in [
        (
            ORDERED_TRIGGER,
            Some(ordered_variables as fn() -> TriggerVariables),
        ),
        (NARROW_TRIGGER, Some(narrow_variables)),
        (STRING_STAMP_TRIGGER, Some(string_stamp_variables)),
        (BARE_TRIGGER, None),
    ] {
        reg.register(Box::new(FakeTrigger { id, variables }))
            .expect("each fake trigger registers under its own id");
    }
    reg
}

fn make(kind_id: &str, into: &str) -> SubActionStep {
    step(
        kind_id,
        SubActionConfig::from([(INTO_KEY.to_owned(), Variant::String(into.to_owned()))]),
        true,
    )
}

fn text(into: &str) -> SubActionStep {
    make(MAKE_TEXT, into)
}

fn disabled(mut step: SubActionStep) -> SubActionStep {
    step.enabled = false;
    step
}

fn holding(kind_id: &str, key: &str, body: &[SubActionStep]) -> SubActionStep {
    step(
        kind_id,
        SubActionConfig::from([(key.to_owned(), encode_chain(body))]),
        true,
    )
}

fn looping(body: &[SubActionStep]) -> SubActionStep {
    holding(LOOP, BODY_KEY, body)
}

fn variable(
    name: &str,
    kind: Option<VariantKind>,
    origin: ScopeOrigin,
    some_triggers_only: bool,
) -> ScopedVariable {
    ScopedVariable {
        name: name.to_owned(),
        kind,
        origin,
        some_triggers_only,
    }
}

fn earlier_text(name: &str) -> ScopedVariable {
    variable(
        name,
        Some(VariantKind::String),
        ScopeOrigin::EarlierStep,
        false,
    )
}

fn loop_local() -> ScopedVariable {
    variable(LOOP_LOCAL, None, ScopeOrigin::EnclosingBody, false)
}

fn names(scope: &[ScopedVariable]) -> Vec<&str> {
    scope
        .iter()
        .map(|variable| variable.name.as_str())
        .collect()
}

fn scope_of(
    action: &Action,
    levels: &[ScopeLevel<'_>],
    triggers: &[TriggerInstance],
) -> Vec<ScopedVariable> {
    variables_in_scope(
        action,
        levels,
        triggers,
        &sub_registry(),
        &trigger_registry(),
    )
}

fn root_scope(chain: Vec<SubActionStep>, step_index: usize) -> Vec<ScopedVariable> {
    let action = action("scope", chain);
    scope_of(
        &action,
        &[ScopeLevel {
            chain: &action.sub_actions,
            step_index,
        }],
        &[],
    )
}

fn trigger_scope(triggers: &[TriggerInstance]) -> Vec<ScopedVariable> {
    let action = action("scope", Vec::new());
    scope_of(
        &action,
        &[ScopeLevel {
            chain: &action.sub_actions,
            step_index: 0,
        }],
        triggers,
    )
}

fn nested_chain() -> Vec<SubActionStep> {
    vec![
        text("before"),
        looping(&[text("sibling"), text("own"), text("later")]),
        text("after"),
    ]
}

fn nested_scope(action: &Action) -> Vec<ScopedVariable> {
    let body = vec![text("sibling"), text("own"), text("later")];
    scope_of(
        action,
        &[
            ScopeLevel {
                chain: &action.sub_actions,
                step_index: 1,
            },
            ScopeLevel {
                chain: &body,
                step_index: 1,
            },
        ],
        &[],
    )
}

fn random_pick_action() -> Action {
    Action {
        execution_mode: ExecutionMode::RandomPick,
        ..action("random pick", nested_chain())
    }
}

fn top_level_scope(action: &Action) -> Vec<ScopedVariable> {
    scope_of(
        action,
        &[ScopeLevel {
            chain: &action.sub_actions,
            step_index: 3,
        }],
        &[],
    )
}

mod trigger_variables {
    use super::*;

    #[test]
    fn keep_declaration_order_leaving_out_legacy_aliases() {
        let scope = trigger_scope(&[trigger_of(ORDERED_TRIGGER)]);

        assert_eq!(
            scope,
            vec![
                variable(
                    "zeta",
                    Some(VariantKind::String),
                    ScopeOrigin::Trigger,
                    false
                ),
                variable("alpha", Some(VariantKind::Int), ScopeOrigin::Trigger, false),
            ]
        );
    }

    #[test]
    fn name_only_some_triggers_declare_is_marked_some_triggers_only() {
        let scope = trigger_scope(&[trigger_of(ORDERED_TRIGGER), trigger_of(NARROW_TRIGGER)]);

        let marks: Vec<(&str, bool)> = scope
            .iter()
            .map(|variable| (variable.name.as_str(), variable.some_triggers_only))
            .collect();
        assert_eq!(marks, vec![("zeta", true), ("alpha", false)]);
    }

    #[test]
    fn trigger_without_declared_variables_contributes_nothing() {
        assert_eq!(trigger_scope(&[trigger_of(BARE_TRIGGER)]), Vec::new());
    }

    #[test]
    fn later_producer_takes_over_kind_and_origin_of_trigger_name() {
        let action = action("scope", vec![make(MAKE_DATE, "stamp")]);

        let scope = scope_of(
            &action,
            &[ScopeLevel {
                chain: &action.sub_actions,
                step_index: 1,
            }],
            &[trigger_of(STRING_STAMP_TRIGGER), trigger_of(NARROW_TRIGGER)],
        );

        assert_eq!(
            scope.iter().find(|variable| variable.name == "stamp"),
            Some(&variable(
                "stamp",
                Some(VariantKind::Datetime),
                ScopeOrigin::EarlierStep,
                false
            ))
        );
    }
}

mod earlier_steps {
    use super::*;

    #[rstest]
    #[case::first_step(0, vec![])]
    #[case::second_step(1, vec!["first"])]
    #[case::last_step(2, vec!["first", "second"])]
    #[case::after_chain(3, vec!["first", "second", "third"])]
    #[case::index_past_chain(9, vec!["first", "second", "third"])]
    fn step_sees_only_outputs_of_steps_before_it(
        #[case] step_index: usize,
        #[case] expected: Vec<&str>,
    ) {
        let scope = root_scope(
            vec![text("first"), text("second"), text("third")],
            step_index,
        );

        assert_eq!(names(&scope), expected);
    }

    #[rstest]
    #[case::disabled_producer(vec![disabled(text("off")), text("on")])]
    #[case::producer_in_disabled_container(vec![
        disabled(holding(BRANCH, THEN_KEY, &[text("off")])),
        text("on"),
    ])]
    fn disabled_step_contributes_no_outputs(#[case] chain: Vec<SubActionStep>) {
        let scope = root_scope(chain, 2);

        assert_eq!(names(&scope), vec!["on"]);
    }

    #[test]
    fn outputs_produced_inside_earlier_steps_body_are_in_scope_after_it() {
        let scope = root_scope(vec![holding(BRANCH, THEN_KEY, &[text("inner")])], 1);

        assert_eq!(scope, vec![earlier_text("inner")]);
    }

    #[test]
    fn fixed_output_alone_carries_no_kind() {
        let scope = root_scope(vec![step(FIXED, SubActionConfig::new(), true)], 2);

        assert_eq!(
            scope
                .iter()
                .find(|variable| variable.name == FIXED_OUT)
                .map(|variable| variable.kind),
            Some(None)
        );
    }

    #[test]
    fn fixed_output_keeps_kind_already_known_for_same_name() {
        let scope = root_scope(
            vec![
                make(MAKE_DATE, FIXED_OUT),
                step(FIXED, SubActionConfig::new(), true),
            ],
            2,
        );

        assert_eq!(
            scope
                .iter()
                .find(|variable| variable.name == FIXED_OUT)
                .map(|variable| variable.kind),
            Some(Some(VariantKind::Datetime))
        );
    }
}

mod loop_locals {
    use super::*;

    #[test]
    fn loop_local_is_out_of_scope_after_its_loop() {
        let scope = root_scope(vec![looping(&[text("inner")])], 1);

        assert_eq!(names(&scope), vec!["inner"]);
    }

    #[test]
    fn nested_step_sees_outer_steps_then_loop_locals_then_siblings() {
        let scope = nested_scope(&action("scope", nested_chain()));

        assert_eq!(
            scope,
            vec![
                earlier_text("before"),
                loop_local(),
                earlier_text("sibling")
            ]
        );
    }

    #[test]
    fn disabled_enclosing_loop_lends_no_locals_to_its_body() {
        let mut chain = nested_chain();
        chain[1].enabled = false;

        let scope = nested_scope(&action("scope", chain));

        assert_eq!(names(&scope), vec!["before", "sibling"]);
    }
}

mod execution_mode {
    use super::*;

    #[test]
    fn top_level_step_of_random_pick_action_sees_no_sibling_outputs() {
        assert_eq!(top_level_scope(&random_pick_action()), Vec::new());
    }

    #[test]
    fn nested_levels_of_random_pick_action_stay_sequential() {
        assert_eq!(
            nested_scope(&random_pick_action()),
            vec![loop_local(), earlier_text("sibling")]
        );
    }

    #[test]
    fn top_level_step_of_concurrent_action_sees_earlier_sibling_outputs() {
        let concurrent = Action {
            concurrent: true,
            ..action("concurrent", nested_chain())
        };
        let sequential = action("sequential", nested_chain());

        let scope = top_level_scope(&concurrent);

        assert!(!scope.is_empty(), "earlier steps must lend their outputs");
        assert_eq!(scope, top_level_scope(&sequential));
    }
}
