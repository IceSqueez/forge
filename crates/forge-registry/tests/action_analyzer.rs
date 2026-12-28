#![expect(clippy::expect_used, reason = "helpers outside #[test] functions")]

use std::collections::HashSet;

use rstest::rstest;

use forge_registry::{
    ActorBlock, ActorIdentity, CASE_CHAIN_KEY, CodeKind, CodeLanguage, ConfigProblem, Finding,
    FormField, HealthSeverity, LOOP_KIND_ID, LoginSlot, ProducedVariable, StepHealth, SubActionIo,
    SubActionRegistry, TriggerRegistry, TriggerVariables, UndecodableReason, analyze, flag_failed,
    flag_switched_off,
};
use forge_registry::{ActorRole, ActorSlot, CanonicalVariable};
use forge_types::{
    Action, DeclaredVariable, ExecutionMode, IntegrationId, MessageCode, MessageRef, PlatformId,
    SubActionConfig, SubActionOutcome, SubActionStep, TriggerInstance, Variant, VariantKind,
    VerbatimText,
};

use crate::fakes;
use crate::fakes::{FakeTrigger, action, encode_chain, runner, step, trigger_of};

const BRANCH_KIND: &str = "fake.branch";
const THEN_CHAIN_KEY: &str = "then_chain";
const LOOP_BODY_KEY: &str = "body";
const SWITCH_KIND: &str = "fake.switch";
const CASES_KEY: &str = "cases";
const DEFAULT_CHAIN_KEY: &str = "default_chain";
const CONSUMER_KIND: &str = "chat.send";
const MESSAGE_KEY: &str = "message";
const LEGACY_TRIGGER: &str = "stub.chat_with_legacy";
const CANONICAL_TRIGGER: &str = "stub.chat_canonical";
const LEGACY_NAME: &str = "username";
const PRODUCER_KIND: &str = "fake.producer";
const SCOPED_KIND: &str = "fake.scoped";
const SCOPED_BODY_KEY: &str = "scoped_body";
const DECLARED_VAR: &str = "probe.result";
const OBS_SCENE: &str = "obs.scene.set";
const TWITCH_SEND: &str = "twitch.chat.send";
const CORE_LOG: &str = "core.log";

fn sub_chain(key: &'static str) -> FormField {
    FormField::SubChain { key, label: key }
}

fn flow_registry() -> SubActionRegistry {
    let mut reg = SubActionRegistry::new();
    for nesting in [
        fakes::FakeRunner {
            fields: vec![sub_chain(THEN_CHAIN_KEY)],
            ..runner(BRANCH_KIND)
        },
        fakes::FakeRunner {
            fields: vec![sub_chain(LOOP_BODY_KEY)],
            ..runner(LOOP_KIND_ID)
        },
        fakes::FakeRunner {
            fields: vec![
                FormField::CaseList {
                    key: CASES_KEY,
                    label: CASES_KEY,
                },
                sub_chain(DEFAULT_CHAIN_KEY),
            ],
            ..runner(SWITCH_KIND)
        },
    ] {
        reg.register(Box::new(nesting))
            .expect("each nesting fake registers under its own id");
    }
    reg
}

fn chatter(_event: &forge_events::Event) -> ActorIdentity {
    ActorIdentity {
        id: "sample-user-1".to_owned(),
        display_name: "SampleFan".to_owned(),
        login: Some("~samplefan".to_owned()),
    }
}

fn canonical_actor_only() -> TriggerVariables {
    TriggerVariables::new().actor(
        ActorBlock {
            role: ActorRole::Principal,
            platform: PlatformId::Kick,
            login: LoginSlot::Declared,
        },
        chatter,
    )
}

fn canonical_actor_plus_legacy_username() -> TriggerVariables {
    canonical_actor_only().legacy(
        LEGACY_NAME,
        CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
    )
}

type Declaring = (&'static str, fn() -> TriggerVariables);

fn triggers(declaring: &[Declaring]) -> TriggerRegistry {
    let mut reg = TriggerRegistry::new();
    for (id, variables) in declaring {
        reg.register(Box::new(FakeTrigger {
            id,
            variables: Some(*variables),
        }))
        .expect("each fake trigger registers under its own id");
    }
    reg
}

fn consumer(template: &str) -> SubActionStep {
    step(
        CONSUMER_KIND,
        SubActionConfig::from([(MESSAGE_KEY.to_owned(), Variant::String(template.to_owned()))]),
        true,
    )
}

fn action_consuming(templates: &[&str]) -> Action {
    action(
        "stub action",
        templates.iter().map(|t| consumer(t)).collect(),
    )
}

fn nesting(kind_id: &str, key: &str, body: &[SubActionStep]) -> SubActionStep {
    step(
        kind_id,
        SubActionConfig::from([(key.to_owned(), encode_chain(body))]),
        true,
    )
}

fn branch(body: Vec<SubActionStep>) -> SubActionStep {
    nesting(BRANCH_KIND, THEN_CHAIN_KEY, &body)
}

fn inside_loop(body: Vec<SubActionStep>) -> SubActionStep {
    nesting(LOOP_KIND_ID, LOOP_BODY_KEY, &body)
}

fn inside_case(body: Vec<SubActionStep>) -> SubActionStep {
    let case = SubActionConfig::from([
        ("match".to_owned(), Variant::String("a".to_owned())),
        (CASE_CHAIN_KEY.to_owned(), encode_chain(&body)),
    ]);
    step(
        SWITCH_KIND,
        SubActionConfig::from([(
            CASES_KEY.to_owned(),
            Variant::Array(vec![Variant::Object(case)]),
        )]),
        true,
    )
}

fn inside_default(body: Vec<SubActionStep>) -> SubActionStep {
    nesting(SWITCH_KIND, DEFAULT_CHAIN_KEY, &body)
}

fn plain(kind_id: &str) -> SubActionStep {
    step(kind_id, SubActionConfig::new(), true)
}

fn command_line_only() -> TriggerVariables {
    TriggerVariables::new().command_line(|_| String::new())
}

const SILENT_TRIGGER: &str = "stub.silent";

fn triggers_with_a_silent_one() -> TriggerRegistry {
    let mut reg = triggers(&[(LEGACY_TRIGGER, canonical_actor_plus_legacy_username)]);
    reg.register(Box::new(FakeTrigger {
        id: SILENT_TRIGGER,
        variables: None,
    }))
    .expect("the silent trigger registers under its own id");
    reg
}

fn declaring_registry(io: SubActionIo) -> SubActionRegistry {
    let mut reg = SubActionRegistry::new();
    reg.register(Box::new(fakes::FakeRunner {
        io: io.clone(),
        ..runner(PRODUCER_KIND)
    }))
    .expect("the producing fake registers");
    reg.register(Box::new(fakes::FakeRunner {
        fields: vec![sub_chain(SCOPED_BODY_KEY)],
        io,
        ..runner(SCOPED_KIND)
    }))
    .expect("the scoping fake registers");
    reg
}

fn fixed_output() -> SubActionIo {
    SubActionIo {
        fixed_outputs: vec![DECLARED_VAR.to_owned()],
        ..SubActionIo::default()
    }
}

fn body_local() -> SubActionIo {
    SubActionIo {
        body_locals: vec![DECLARED_VAR.to_owned()],
        ..SubActionIo::default()
    }
}

fn seeded_health(steps: Vec<SubActionStep>, registry: &SubActionRegistry) -> Vec<StepHealth> {
    analyze(
        &action("declarations", steps.clone()),
        &[trigger_of(CANONICAL_TRIGGER)],
        &vec![None; steps.len()],
        registry,
        &triggers(&[(CANONICAL_TRIGGER, canonical_actor_only)]),
    )
}

fn unknown_declared() -> StepHealth {
    StepHealth {
        findings: vec![Finding::UnknownVariable(DECLARED_VAR.to_owned())],
    }
}

fn token() -> String {
    format!("%{DECLARED_VAR}%")
}

fn obs() -> IntegrationId {
    IntegrationId::new("obs")
}

fn owned_registry() -> SubActionRegistry {
    let mut registry = SubActionRegistry::new();
    registry
        .register(Box::new(fakes::FakeRunner {
            fields: vec![sub_chain(THEN_CHAIN_KEY)],
            ..runner(BRANCH_KIND)
        }))
        .expect("the container fake registers");
    for (kind, owner) in [(OBS_SCENE, "obs"), (TWITCH_SEND, "twitch")] {
        registry
            .owned_by(IntegrationId::from_static(owner))
            .register(Box::new(runner(kind)))
            .expect("every owned fake carries its own id");
    }
    registry
}

fn container(body: Vec<SubActionStep>, enabled: bool) -> SubActionStep {
    SubActionStep {
        enabled,
        ..branch(body)
    }
}

fn owned(kind_id: &str, enabled: bool) -> SubActionStep {
    step(kind_id, SubActionConfig::new(), enabled)
}

#[derive(Clone, Copy, Debug)]
enum Gate {
    SwitchedOff,
    Failed,
}

impl Gate {
    fn flag(
        self,
        steps: &[SubActionStep],
        registry: &SubActionRegistry,
        gated: &HashSet<IntegrationId>,
        health: &mut [StepHealth],
    ) {
        match self {
            Gate::SwitchedOff => flag_switched_off(steps, registry, gated, health),
            Gate::Failed => flag_failed(steps, registry, gated, health),
        }
    }

    fn own_owner(self, health: &StepHealth) -> Option<&IntegrationId> {
        match self {
            Gate::SwitchedOff => health.disabled_integration(),
            Gate::Failed => health.failed_integration(),
        }
    }

    fn other_owner(self, health: &StepHealth) -> Option<&IntegrationId> {
        match self {
            Gate::SwitchedOff => health.failed_integration(),
            Gate::Failed => health.disabled_integration(),
        }
    }
}

fn gated_health(gate: Gate, steps: &[SubActionStep], gated: &[IntegrationId]) -> Vec<StepHealth> {
    let mut health = vec![StepHealth::default(); steps.len()];
    gate.flag(
        steps,
        &owned_registry(),
        &gated.iter().cloned().collect(),
        &mut health,
    );
    health
}

fn flagged_owners(
    gate: Gate,
    steps: &[SubActionStep],
    gated: &[IntegrationId],
) -> Vec<Option<IntegrationId>> {
    gated_health(gate, steps, gated)
        .iter()
        .map(|step| gate.own_owner(step).cloned())
        .collect()
}

const STAMP: &str = "stamp";
const STAMP_TRIGGER: &str = "stub.stamped";
const OTHER_STAMP_TRIGGER: &str = "stub.stamped_again";
const INT_STAMP_TRIGGER: &str = "stub.counted";
const CODE_KIND: &str = "fake.code";
const CODE_KEY: &str = "script";
const CHECKED_KIND: &str = "fake.checked";
const CHECKED_FIELD: &str = "pattern";

fn check_failure() -> ConfigProblem {
    ConfigProblem::field(CHECKED_FIELD, forge_registry::invalid_id())
}
const INTO_VAR_KEY: &str = "into_var";

fn stamp_as(kind: VariantKind) -> TriggerVariables {
    TriggerVariables::new().event_specific(
        DeclaredVariable {
            name: STAMP.to_owned(),
            kind,
            synthesis: None,
        },
        |_| Variant::Int(0),
    )
}

fn string_stamp() -> TriggerVariables {
    stamp_as(VariantKind::String)
}

fn int_stamp() -> TriggerVariables {
    stamp_as(VariantKind::Int)
}

fn datetime_stamp() -> TriggerVariables {
    stamp_as(VariantKind::Datetime)
}

fn producing(kind: VariantKind) -> SubActionIo {
    SubActionIo {
        produces: vec![ProducedVariable {
            output_name_key: INTO_VAR_KEY.to_owned(),
            kind: Some(kind),
            label: "Output".to_owned(),
        }],
        ..SubActionIo::default()
    }
}

fn stamp_fixed_output() -> SubActionIo {
    SubActionIo {
        fixed_outputs: vec![STAMP.to_owned()],
        ..SubActionIo::default()
    }
}

fn stamp_body_local() -> SubActionIo {
    SubActionIo {
        body_locals: vec![STAMP.to_owned()],
        ..SubActionIo::default()
    }
}

fn produce_stamp() -> SubActionStep {
    step(
        PRODUCER_KIND,
        SubActionConfig::from([(INTO_VAR_KEY.to_owned(), Variant::String(STAMP.to_owned()))]),
        true,
    )
}

fn date_registry(io: SubActionIo) -> SubActionRegistry {
    let mut reg = declaring_registry(io);
    for nesting in [
        fakes::FakeRunner {
            fields: vec![sub_chain(THEN_CHAIN_KEY)],
            ..runner(BRANCH_KIND)
        },
        fakes::FakeRunner {
            fields: vec![sub_chain(LOOP_BODY_KEY)],
            ..runner(LOOP_KIND_ID)
        },
        fakes::FakeRunner {
            fields: vec![
                FormField::CaseList {
                    key: CASES_KEY,
                    label: CASES_KEY,
                },
                sub_chain(DEFAULT_CHAIN_KEY),
            ],
            ..runner(SWITCH_KIND)
        },
        fakes::FakeRunner {
            fields: vec![FormField::Code {
                key: CODE_KEY,
                label: CODE_KEY,
                language: CodeLanguage::Rhai,
                kind: CodeKind::Script,
            }],
            ..runner(CODE_KIND)
        },
        fakes::FakeRunner {
            config_error: Some(check_failure()),
            checks_while_editing: true,
            ..runner(CHECKED_KIND)
        },
    ] {
        reg.register(Box::new(nesting))
            .expect("each date-analysis fake registers under its own id");
    }
    reg
}

fn stamp_triggers() -> TriggerRegistry {
    triggers(&[
        (STAMP_TRIGGER, string_stamp),
        (OTHER_STAMP_TRIGGER, datetime_stamp),
        (INT_STAMP_TRIGGER, int_stamp),
        (CANONICAL_TRIGGER, canonical_actor_only),
    ])
}

fn health_with(
    steps: Vec<SubActionStep>,
    instances: &[TriggerInstance],
    io: SubActionIo,
    trigger_registry: &TriggerRegistry,
) -> Vec<StepHealth> {
    analyze(
        &action("dates", steps.clone()),
        instances,
        &vec![None; steps.len()],
        &date_registry(io),
        trigger_registry,
    )
}

fn findings(list: Vec<Finding>) -> StepHealth {
    StepHealth { findings: list }
}

fn not_datetime() -> StepHealth {
    findings(vec![Finding::DateFormatOnNonDatetime(STAMP.to_owned())])
}

fn date_reason(name: &'static str) -> MessageRef {
    MessageRef::new(MessageCode::from_static("condition", name))
}

fn invalid_pattern() -> Finding {
    Finding::InvalidDatePattern {
        name: STAMP.to_owned(),
        pattern: "qq".to_owned(),
        reason: date_reason("date_pattern_unsupported_letter")
            .with_arg("letter", VerbatimText::new("q"))
            .with_arg("position", 0_usize),
    }
}

fn formatted(pattern: &str) -> String {
    format!("%{STAMP}:{pattern}%")
}

fn named_output() -> SubActionIo {
    SubActionIo {
        produces: vec![ProducedVariable {
            output_name_key: INTO_VAR_KEY.to_owned(),
            kind: Some(VariantKind::String),
            label: "Output".to_owned(),
        }],
        ..SubActionIo::default()
    }
}

fn producing_into(name: &str) -> SubActionStep {
    step(
        PRODUCER_KIND,
        SubActionConfig::from([(INTO_VAR_KEY.to_owned(), Variant::String(name.to_owned()))]),
        true,
    )
}

fn unknown(name: &str) -> StepHealth {
    findings(vec![Finding::UnknownVariable(name.to_owned())])
}

mod trigger_variables {
    use super::*;

    fn legacy_trigger_health(template: &str) -> Vec<StepHealth> {
        analyze(
            &action_consuming(&[template]),
            &[trigger_of(LEGACY_TRIGGER)],
            &[None],
            &flow_registry(),
            &triggers(&[(LEGACY_TRIGGER, canonical_actor_plus_legacy_username)]),
        )
    }

    #[test]
    fn legacy_name_step_consumes_is_not_reported_unknown() {
        assert_eq!(
            legacy_trigger_health("%username%"),
            vec![StepHealth::default()]
        );
    }

    #[test]
    fn name_no_trigger_declares_is_reported_unknown() {
        assert_eq!(
            legacy_trigger_health("%not_declared_anywhere%"),
            vec![unknown("not_declared_anywhere")]
        );
    }

    fn command_line_health(reference: &str) -> Vec<StepHealth> {
        analyze(
            &action_consuming(&[reference]),
            &[trigger_of(CANONICAL_TRIGGER)],
            &[None],
            &flow_registry(),
            &triggers(&[(CANONICAL_TRIGGER, command_line_only)]),
        )
    }

    #[rstest]
    #[case::array_index("%command.args.0%")]
    #[case::sibling_text("%command.tail%")]
    fn path_below_declared_array_is_known(#[case] reference: &str) {
        assert_eq!(command_line_health(reference), vec![StepHealth::default()]);
    }

    #[rstest]
    #[case::undeclared_path("%command.other.0%", "command.other.0")]
    #[case::bare_prefix("%command%", "command")]
    fn other_dotted_name_is_unknown(#[case] reference: &str, #[case] name: &str) {
        assert_eq!(command_line_health(reference), vec![unknown(name)]);
    }

    #[test]
    fn legacy_name_only_one_of_two_triggers_declares_is_reported_some_triggers_only() {
        let health = analyze(
            &action_consuming(&["%username%"]),
            &[trigger_of(LEGACY_TRIGGER), trigger_of(CANONICAL_TRIGGER)],
            &[None],
            &flow_registry(),
            &triggers(&[
                (LEGACY_TRIGGER, canonical_actor_plus_legacy_username),
                (CANONICAL_TRIGGER, canonical_actor_only),
            ]),
        );

        assert_eq!(
            health,
            vec![findings(vec![Finding::SomeTriggersOnly(
                LEGACY_NAME.to_owned()
            )])],
        );
    }

    fn beside_silent_health(template: &str) -> Vec<StepHealth> {
        analyze(
            &action_consuming(&[template]),
            &[trigger_of(LEGACY_TRIGGER), trigger_of(SILENT_TRIGGER)],
            &[None],
            &flow_registry(),
            &triggers_with_a_silent_one(),
        )
    }

    #[test]
    fn declared_name_is_some_triggers_only_beside_undeclared_trigger() {
        assert_eq!(
            beside_silent_health("%username%"),
            vec![findings(vec![Finding::SomeTriggersOnly(
                LEGACY_NAME.to_owned()
            )])],
        );
    }

    #[test]
    fn undeclared_name_is_unverifiable_beside_undeclared_trigger() {
        assert_eq!(
            beside_silent_health("%not_declared_anywhere%"),
            vec![findings(vec![Finding::UnverifiableVariable(
                "not_declared_anywhere".to_owned()
            )])],
        );
    }

    #[test]
    fn every_variable_is_unverifiable_with_only_undeclared_triggers() {
        let health = analyze(
            &action_consuming(&["%username%"]),
            &[
                trigger_of(SILENT_TRIGGER),
                trigger_of("stub.never_registered"),
            ],
            &[None],
            &flow_registry(),
            &triggers_with_a_silent_one(),
        );

        assert_eq!(
            health,
            vec![findings(vec![Finding::UnverifiableVariable(
                LEGACY_NAME.to_owned()
            )])],
        );
    }

    #[test]
    fn analysis_without_trigger_seed_reports_no_variable_findings() {
        let health = analyze(
            &action_consuming(&["%not_declared_anywhere%"]),
            &[],
            &[None],
            &flow_registry(),
            &triggers(&[]),
        );

        assert_eq!(health, vec![StepHealth::default()]);
    }

    #[rstest]
    #[case::formatted_token_resolves_name_before_first_colon(
        "%stamp:HH:mm%",
        StepHealth::default()
    )]
    #[case::token_padded_with_spaces_is_literal_text(
        "% not_declared_anywhere %",
        StepHealth::default()
    )]
    #[case::formatted_token_naming_nothing_is_only_unknown(
        "%not_declared_anywhere:HH%",
        unknown("not_declared_anywhere")
    )]
    fn findings_read_tokens_way_interpolation_does(
        #[case] template: &str,
        #[case] expected: StepHealth,
    ) {
        let health = health_with(
            vec![consumer(template)],
            &[trigger_of(OTHER_STAMP_TRIGGER)],
            SubActionIo::default(),
            &stamp_triggers(),
        );

        assert_eq!(health, vec![expected]);
    }
}

mod last_run {
    use super::*;

    #[test]
    fn failed_last_run_marks_only_its_step() {
        let health = analyze(
            &action_consuming(&["plain", "plain"]),
            &[],
            &[
                Some(SubActionOutcome::Success),
                Some(SubActionOutcome::Failed(
                    VerbatimText::new("timed out").into(),
                )),
            ],
            &flow_registry(),
            &triggers(&[]),
        );

        assert_eq!(
            health,
            vec![
                StepHealth::default(),
                findings(vec![Finding::LastRunFailed(
                    VerbatimText::new("timed out").into()
                )]),
            ],
        );
    }
}

mod declared_outputs {
    use super::*;

    #[rstest]
    #[case::as_fixed_output(fixed_output(), StepHealth::default())]
    #[case::only_as_body_local(body_local(), unknown_declared())]
    #[case::nowhere(SubActionIo::default(), unknown_declared())]
    fn fixed_output_is_in_scope_for_steps_after_its_producer(
        #[case] io: SubActionIo,
        #[case] expected: StepHealth,
    ) {
        let health = seeded_health(
            vec![plain(PRODUCER_KIND), consumer(&token())],
            &declaring_registry(io),
        );

        assert_eq!(health[1], expected);
    }

    #[rstest]
    #[case::concurrent(Action { concurrent: true, ..action("concurrent", Vec::new()) }, StepHealth::default())]
    #[case::random_pick(
        Action { execution_mode: ExecutionMode::RandomPick, ..action("random pick", Vec::new()) },
        findings(vec![Finding::IsolatedSibling(DECLARED_VAR.to_owned())])
    )]
    fn sibling_output_is_isolated_only_in_random_pick_action(
        #[case] shape: Action,
        #[case] expected: StepHealth,
    ) {
        let steps = vec![plain(PRODUCER_KIND), consumer(&token())];
        let shaped = Action {
            sub_actions: action("steps", steps.clone()).sub_actions,
            ..shape
        };

        let health = analyze(
            &shaped,
            &[trigger_of(CANONICAL_TRIGGER)],
            &vec![None; steps.len()],
            &declaring_registry(fixed_output()),
            &triggers(&[(CANONICAL_TRIGGER, canonical_actor_only)]),
        );

        assert_eq!(health[1], expected);
    }

    #[test]
    fn fixed_output_consumed_before_its_producer_is_produced_later() {
        let health = seeded_health(
            vec![consumer(&token()), plain(PRODUCER_KIND)],
            &declaring_registry(fixed_output()),
        );

        assert_eq!(
            health[0],
            findings(vec![Finding::ProducedLater(DECLARED_VAR.to_owned())])
        );
    }

    #[rstest]
    #[case::as_body_local(body_local(), StepHealth::default())]
    #[case::only_as_fixed_output(
        fixed_output(),
        findings(vec![Finding::ProducedLater(DECLARED_VAR.to_owned())])
    )]
    #[case::nowhere(SubActionIo::default(), unknown_declared())]
    fn body_local_is_in_scope_inside_its_steps_body(
        #[case] io: SubActionIo,
        #[case] expected: StepHealth,
    ) {
        let health = seeded_health(
            vec![nesting(SCOPED_KIND, SCOPED_BODY_KEY, &[consumer(&token())])],
            &declaring_registry(io),
        );

        assert_eq!(health[0], expected);
    }

    #[test]
    fn body_local_is_out_of_scope_after_its_step() {
        let health = seeded_health(
            vec![
                nesting(SCOPED_KIND, SCOPED_BODY_KEY, &[]),
                consumer(&token()),
            ],
            &declaring_registry(body_local()),
        );

        assert_eq!(health[1], unknown_declared());
    }

    #[rstest]
    #[case::dotted("%regex.matched%", "%regex.matched%")]
    #[case::hyphenated("a-b", "%a-b%")]
    fn output_name_resolves_its_own_token(#[case] output: &str, #[case] reference: &str) {
        let health = seeded_health(
            vec![producing_into(output), consumer(reference)],
            &declaring_registry(named_output()),
        );

        assert_eq!(health[1], StepHealth::default());
    }

    #[rstest]
    #[case::dotted("%regex.matched%", "%regex.matched.0%")]
    #[case::unicode(
        "%\u{434}\u{43e}\u{43d}\u{430}\u{442}%",
        "%\u{434}\u{43e}\u{43d}\u{430}\u{442}.\u{441}\u{443}\u{43c}\u{430}%"
    )]
    fn output_name_resolves_paths_below_it(#[case] output: &str, #[case] reference: &str) {
        let health = seeded_health(
            vec![producing_into(output), consumer(reference)],
            &declaring_registry(named_output()),
        );

        assert_eq!(health[1], StepHealth::default());
    }

    #[rstest]
    #[case::first_segment_only("%regex.matched%", "%regex%", "regex")]
    #[case::sibling_path("%regex.matched%", "%regex.other%", "regex.other")]
    #[case::first_word_of_spaced_name("has space", "%has%", "has")]
    fn only_whole_dotted_output_name_roots_reference(
        #[case] output: &str,
        #[case] reference: &str,
        #[case] name: &str,
    ) {
        let health = seeded_health(
            vec![producing_into(output), consumer(reference)],
            &declaring_registry(named_output()),
        );

        assert_eq!(health[1], unknown(name));
    }
}

mod integration_gates {
    use super::*;

    #[rstest]
    #[case::enabled_owned_step(
        vec![owned(CORE_LOG, true), owned(OBS_SCENE, true)],
        vec![None, Some(obs())]
    )]
    #[case::disabled_step(vec![owned(OBS_SCENE, false)], vec![None])]
    #[case::nested_under_enabled_container_flags_top_step(
        vec![container(vec![owned(OBS_SCENE, true)], true)],
        vec![Some(obs())]
    )]
    #[case::nested_under_disabled_container(
        vec![container(vec![owned(OBS_SCENE, true)], false)],
        vec![None]
    )]
    #[case::disabled_step_under_enabled_container(
        vec![container(vec![owned(OBS_SCENE, false)], true)],
        vec![None]
    )]
    #[case::owned_by_ungated_integration(vec![owned(TWITCH_SEND, true)], vec![None])]
    #[case::unowned_steps(
        vec![owned(CORE_LOG, true), container(vec![owned(CORE_LOG, true)], true)],
        vec![None, None]
    )]
    fn flag_only_enabled_step_reaching_gated_integration(
        #[case] steps: Vec<SubActionStep>,
        #[case] expected: Vec<Option<IntegrationId>>,
    ) {
        for gate in [Gate::SwitchedOff, Gate::Failed] {
            assert_eq!(flagged_owners(gate, &steps, &[obs()]), expected, "{gate:?}");
        }
    }

    #[test]
    fn gate_raises_no_finding_of_other_gate() {
        for gate in [Gate::SwitchedOff, Gate::Failed] {
            let health = gated_health(gate, &[owned(OBS_SCENE, true)], &[obs()]);

            assert_eq!(gate.other_owner(&health[0]), None, "{gate:?}");
        }
    }
}

mod date_formats {
    use super::*;

    #[test]
    fn code_field_is_scanned_neither_for_variables_nor_for_date_patterns() {
        let script = step(
            CODE_KIND,
            SubActionConfig::from([(
                CODE_KEY.to_owned(),
                Variant::String("%not_declared_anywhere% %stamp:qq%".to_owned()),
            )]),
            true,
        );

        let health = health_with(
            vec![script],
            &[trigger_of(OTHER_STAMP_TRIGGER)],
            SubActionIo::default(),
            &stamp_triggers(),
        );

        assert_eq!(health, vec![StepHealth::default()]);
    }

    #[rstest]
    #[case::string_trigger_variable(
        vec![consumer(&formatted("HH:mm"))],
        vec![trigger_of(STAMP_TRIGGER)],
        SubActionIo::default()
    )]
    #[case::integer_trigger_variable(
        vec![consumer(&formatted("HH:mm"))],
        vec![trigger_of(INT_STAMP_TRIGGER)],
        SubActionIo::default()
    )]
    #[case::step_output_declared_string(
        vec![produce_stamp(), consumer(&formatted("HH:mm"))],
        vec![trigger_of(CANONICAL_TRIGGER)],
        producing(VariantKind::String)
    )]
    fn format_on_variable_every_source_declares_non_datetime_warns(
        #[case] steps: Vec<SubActionStep>,
        #[case] instances: Vec<TriggerInstance>,
        #[case] io: SubActionIo,
    ) {
        let health = health_with(steps, &instances, io, &stamp_triggers());

        assert_eq!(health.last(), Some(&not_datetime()));
    }

    #[rstest]
    #[case::datetime_trigger_variable(
        vec![consumer(&formatted("HH:mm"))],
        vec![trigger_of(OTHER_STAMP_TRIGGER)],
        SubActionIo::default()
    )]
    #[case::step_output_declared_datetime(
        vec![produce_stamp(), consumer(&formatted("HH:mm"))],
        vec![trigger_of(CANONICAL_TRIGGER)],
        producing(VariantKind::Datetime)
    )]
    #[case::string_trigger_variable_overwritten_with_datetime(
        vec![produce_stamp(), consumer(&formatted("HH:mm"))],
        vec![trigger_of(STAMP_TRIGGER)],
        producing(VariantKind::Datetime)
    )]
    #[case::string_from_one_trigger_datetime_from_another(
        vec![consumer(&formatted("HH:mm"))],
        vec![trigger_of(STAMP_TRIGGER), trigger_of(OTHER_STAMP_TRIGGER)],
        SubActionIo::default()
    )]
    #[case::fixed_output_without_declared_kind(
        vec![plain(PRODUCER_KIND), consumer(&formatted("HH:mm"))],
        vec![trigger_of(CANONICAL_TRIGGER)],
        stamp_fixed_output()
    )]
    #[case::body_local_without_declared_kind(
        vec![nesting(SCOPED_KIND, SCOPED_BODY_KEY, &[consumer(&formatted("HH:mm"))])],
        vec![trigger_of(CANONICAL_TRIGGER)],
        stamp_body_local()
    )]
    fn format_on_variable_some_source_may_hold_datetime_is_silent(
        #[case] steps: Vec<SubActionStep>,
        #[case] instances: Vec<TriggerInstance>,
        #[case] io: SubActionIo,
    ) {
        let health = health_with(steps, &instances, io, &stamp_triggers());

        assert_eq!(health.last(), Some(&StepHealth::default()));
    }

    #[test]
    fn non_datetime_variable_formatted_twice_in_one_step_warns_once() {
        let health = health_with(
            vec![consumer("%stamp:HH% at %stamp:dd.MM%")],
            &[trigger_of(STAMP_TRIGGER)],
            SubActionIo::default(),
            &stamp_triggers(),
        );

        assert_eq!(health, vec![not_datetime()]);
    }

    #[test]
    fn format_mismatch_is_not_judged_without_trigger_seed() {
        let health = health_with(
            vec![produce_stamp(), consumer(&formatted("HH:mm"))],
            &[],
            producing(VariantKind::String),
            &stamp_triggers(),
        );

        assert_eq!(health, vec![StepHealth::default(); 2]);
    }

    #[rstest]
    #[case::without_triggers(Vec::new())]
    #[case::with_declaring_trigger(vec![trigger_of(OTHER_STAMP_TRIGGER)])]
    fn invalid_inline_pattern_is_reported(#[case] instances: Vec<TriggerInstance>) {
        let health = health_with(
            vec![consumer(&formatted("qq"))],
            &instances,
            SubActionIo::default(),
            &stamp_triggers(),
        );

        assert_eq!(health, vec![findings(vec![invalid_pattern()])]);
    }

    #[test]
    fn invalid_pattern_on_non_datetime_variable_reports_both_findings() {
        let health = health_with(
            vec![consumer(&formatted("qq"))],
            &[trigger_of(STAMP_TRIGGER)],
            SubActionIo::default(),
            &stamp_triggers(),
        );

        assert_eq!(
            health,
            vec![findings(vec![
                Finding::DateFormatOnNonDatetime(STAMP.to_owned()),
                invalid_pattern(),
            ])]
        );
    }

    fn bad() -> SubActionStep {
        consumer(&formatted("qq"))
    }

    #[rstest]
    #[case::if_branch(branch(vec![bad()]))]
    #[case::loop_body(inside_loop(vec![bad()]))]
    #[case::switch_case(inside_case(vec![bad()]))]
    #[case::switch_default(inside_default(vec![bad()]))]
    #[case::if_nested_in_switch_case(inside_case(vec![branch(vec![bad()])]))]
    fn nested_invalid_pattern_is_reported_once_on_its_top_level_step(
        #[case] placed: SubActionStep,
    ) {
        let health = health_with(
            vec![consumer("fine"), placed],
            &[],
            SubActionIo::default(),
            &stamp_triggers(),
        );

        assert_eq!(
            health,
            vec![StepHealth::default(), findings(vec![invalid_pattern()])]
        );
    }
}

mod step_config {
    use super::*;

    #[rstest]
    #[case::top_level(plain(CHECKED_KIND))]
    #[case::inside_if_branch(branch(vec![plain(CHECKED_KIND)]))]
    fn opted_in_runner_failing_validation_reports_invalid_config_keyed_to_its_field(
        #[case] placed: SubActionStep,
    ) {
        let health = health_with(vec![placed], &[], SubActionIo::default(), &stamp_triggers());

        assert_eq!(
            health,
            vec![findings(vec![Finding::InvalidStepConfig(check_failure())])]
        );
    }

    #[test]
    fn runner_not_opted_in_is_not_validated_while_editing() {
        let mut reg = SubActionRegistry::new();
        reg.register(Box::new(fakes::FakeRunner {
            config_error: Some(check_failure()),
            ..runner(CHECKED_KIND)
        }))
        .expect("the failing fake registers");

        let health = analyze(
            &action("unchecked", vec![plain(CHECKED_KIND)]),
            &[],
            &[None],
            &reg,
            &triggers(&[]),
        );

        assert_eq!(health, vec![StepHealth::default()]);
    }
}

mod disabled_steps {
    use super::*;

    fn off(mut step: SubActionStep) -> SubActionStep {
        step.enabled = false;
        step
    }

    #[rstest]
    #[case::disabled_consumer(off(consumer(&formatted("qq"))))]
    #[case::disabled_opted_in_step(off(plain(CHECKED_KIND)))]
    #[case::disabled_consumer_inside_live_branch(branch(vec![off(consumer(&formatted("qq")))]))]
    #[case::live_steps_inside_disabled_branch(off(branch(vec![
        consumer(&formatted("qq")),
        plain(CHECKED_KIND),
    ])))]
    fn raise_no_date_pattern_or_step_config_finding(#[case] placed: SubActionStep) {
        let health = health_with(vec![placed], &[], SubActionIo::default(), &stamp_triggers());

        assert_eq!(health, vec![StepHealth::default()]);
    }
}

mod unreadable_steps {
    use super::*;

    fn branch_holding_garbage(enabled: bool) -> SubActionStep {
        let mut chain = encode_chain(&[plain(CORE_LOG)]);
        if let Variant::Array(entries) = &mut chain {
            entries.push(Variant::String("not a step".to_owned()));
        }
        step(
            BRANCH_KIND,
            SubActionConfig::from([(THEN_CHAIN_KEY.to_owned(), chain)]),
            enabled,
        )
    }

    fn health_of(placed: SubActionStep) -> Vec<StepHealth> {
        analyze(
            &action("stub action", vec![placed]),
            &[],
            &[None],
            &flow_registry(),
            &TriggerRegistry::new(),
        )
    }

    #[test]
    fn nested_unreadable_step_is_reported_on_enabled_top_level_step() {
        assert_eq!(
            health_of(branch_holding_garbage(true)),
            vec![findings(vec![Finding::UndecodableStep {
                position: 1,
                reason: UndecodableReason::NotAnObject,
            }])]
        );
    }

    #[test]
    fn nested_unreadable_step_is_silent_under_disabled_top_level_step() {
        assert_eq!(
            health_of(branch_holding_garbage(false)),
            vec![StepHealth::default()]
        );
    }
}

mod severity {
    use super::*;

    #[test]
    fn finding_sets_step_severity() {
        let cases: [(Finding, HealthSeverity); 12] = [
            (
                Finding::UnknownVariable(STAMP.to_owned()),
                HealthSeverity::Red,
            ),
            (
                Finding::LastRunFailed(VerbatimText::new("timed out").into()),
                HealthSeverity::Red,
            ),
            (invalid_pattern(), HealthSeverity::Red),
            (
                Finding::InvalidStepConfig(check_failure()),
                HealthSeverity::Red,
            ),
            (
                Finding::UndecodableStep {
                    position: 0,
                    reason: UndecodableReason::MissingKind,
                },
                HealthSeverity::Red,
            ),
            (
                Finding::DateFormatOnNonDatetime(STAMP.to_owned()),
                HealthSeverity::Yellow,
            ),
            (
                Finding::ProducedLater(STAMP.to_owned()),
                HealthSeverity::Yellow,
            ),
            (
                Finding::IsolatedSibling(STAMP.to_owned()),
                HealthSeverity::Yellow,
            ),
            (
                Finding::SomeTriggersOnly(STAMP.to_owned()),
                HealthSeverity::Yellow,
            ),
            (
                Finding::UnverifiableVariable(STAMP.to_owned()),
                HealthSeverity::Yellow,
            ),
            (Finding::IntegrationDisabled(obs()), HealthSeverity::Yellow),
            (Finding::IntegrationFailed(obs()), HealthSeverity::Yellow),
        ];
        for (finding, expected) in cases {
            assert_eq!(findings(vec![finding]).severity(), expected);
        }
    }

    #[test]
    fn step_without_findings_is_green() {
        assert_eq!(StepHealth::default().severity(), HealthSeverity::Green);
    }

    #[test]
    fn step_takes_worst_severity_of_its_findings() {
        let health = findings(vec![
            Finding::DateFormatOnNonDatetime(STAMP.to_owned()),
            invalid_pattern(),
        ]);

        assert_eq!(health.severity(), HealthSeverity::Red);
    }
}
