#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_events::Event;
use forge_events::test_support::NullPublisher;
use std::sync::Arc;

use forge_engine::{ConditionGate, EngineTunables};
use forge_registry::{
    EventFilter, Finding, KindPlatformContract, StepHealth, SubActionRegistry, SubActionRunner,
    TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor, TriggerRegistry, TriggerVariables,
    analyze,
};
use forge_steps::{
    CoreArgsSetRunner, CoreFileWriteRunner, CoreLogicLoopRunner, CoreLogicWaitUntilRunner,
    CoreMathEvaluateRunner, CoreTimeFormatRunner, CoreTimeNowRunner, CoreTimeParseRunner,
    ServerBroadcastRunner,
};
use forge_types::{
    ActionId, DeclaredVariable, PermissionRung, PlatformId, PlatformScope, QueueId,
    SubActionConfig, SubActionStep, TriggerConfig, TriggerInstance, TriggerInstanceId, Variant,
    VariantKind,
};

const SEED_TRIGGER: &str = "stub.seed";

struct SeedTrigger;

impl TriggerCatalogEntry for SeedTrigger {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Chat
    }

    fn label(&self) -> &str {
        SEED_TRIGGER
    }

    fn summary(&self) -> &str {
        SEED_TRIGGER
    }

    fn search_text(&self) -> &str {
        SEED_TRIGGER
    }

    fn icon_name(&self) -> &str {
        "chat"
    }
}

impl TriggerKindDescriptor for SeedTrigger {
    fn id(&self) -> &str {
        SEED_TRIGGER
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: None,
            kind_prefix: None,
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(TriggerVariables::new().event_specific(
            DeclaredVariable {
                name: "seed".to_owned(),
                kind: VariantKind::String,
                synthesis: None,
            },
            |_| Variant::String(String::new()),
        ))
    }
}

fn sub_actions() -> SubActionRegistry {
    let gate = Arc::new(ConditionGate::new(&EngineTunables::default()));
    let mut reg = SubActionRegistry::new();
    reg.register(Box::new(CoreLogicLoopRunner::new(Arc::clone(&gate))))
        .expect("the loop runner registers");
    reg.register(Box::new(CoreLogicWaitUntilRunner::new(gate)))
        .expect("the wait-until runner registers");
    reg.register(Box::new(CoreTimeNowRunner))
        .expect("the time runner registers");
    reg.register(Box::new(CoreTimeFormatRunner))
        .expect("the time format runner registers");
    reg.register(Box::new(CoreTimeParseRunner))
        .expect("the time parse runner registers");
    reg.register(Box::new(
        CoreFileWriteRunner::new(std::path::PathBuf::new()),
    ))
    .expect("the file-write runner registers");
    reg.register(Box::new(ServerBroadcastRunner::new(Arc::new(
        NullPublisher,
    ))))
    .expect("the broadcast runner registers");
    reg.register(Box::new(CoreArgsSetRunner))
        .expect("the argument runner registers");
    reg.register(Box::new(CoreMathEvaluateRunner::new()))
        .expect("the math runner registers");
    reg
}

fn triggers() -> TriggerRegistry {
    let mut reg = TriggerRegistry::new();
    reg.register(Box::new(SeedTrigger))
        .expect("the seed trigger registers");
    reg
}

fn step(kind_id: &str, config: &[(&str, Variant)]) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config: config
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn consuming(names: &[&str]) -> SubActionStep {
    let template = names
        .iter()
        .map(|name| format!("%{name}%"))
        .collect::<String>();
    step("chat.send", &[("message", Variant::String(template))])
}

fn health_of(steps: Vec<SubActionStep>) -> Vec<StepHealth> {
    let action =
        forge_test_support::sequential_action(ActionId::new(), "scope", QueueId::new(), steps);
    let seed = TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: SEED_TRIGGER.to_owned(),
        name: SEED_TRIGGER.to_owned(),
        overrides: TriggerConfig::new(),
        enabled: true,
        user_defined: false,
        platform_scope: PlatformScope::Any,
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::default(),
    };
    analyze(
        &action,
        &[seed],
        &vec![None; action.sub_actions.len()],
        &sub_actions(),
        &triggers(),
    )
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn configured(runner: &dyn SubActionRunner, overrides: &[(&str, Variant)]) -> SubActionStep {
    let mut config = runner.default_config();
    for (key, value) in overrides {
        config.insert((*key).to_owned(), value.clone());
    }
    SubActionStep {
        config,
        ..step(runner.id(), &[])
    }
}

fn hour_of(name: &str) -> SubActionStep {
    step("chat.send", &[("message", text(&format!("%{name}:HH%")))])
}

mod variable_scope {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::loop_outputs(
        step("core.logic.loop", &[]),
        &["loop.iterations_completed", "loop.exit_reason"]
    )]
    #[case::wait_until_outputs(
        step("core.logic.wait_until", &[]),
        &["wait.elapsed_ms", "wait.timed_out"]
    )]
    #[case::time_now_outputs(
        step("core.time.now", &[]),
        &["time.formatted", "time.unix_seconds"]
    )]
    #[case::file_write_outputs(step("core.file.write", &[]), &["file.bytes_written"])]
    #[case::args_set_name(step("core.args.set", &[("name", text("greeting"))]), &["greeting"])]
    #[case::math_into_var(step("core.math.evaluate", &[("into_var", text("total"))]), &["total"])]
    fn written_variable_in_scope_for_later_steps(
        #[case] producer: SubActionStep,
        #[case] written: &[&str],
    ) {
        let health = health_of(vec![producer, consuming(written)]);

        assert_eq!(health[1], StepHealth::default());
    }

    #[test]
    fn loop_body_sees_index_with_item() {
        let body = Variant::Array(vec![Variant::Object(SubActionConfig::from([
            ("kind_id".to_owned(), text("chat.send")),
            (
                "config".to_owned(),
                Variant::Object(SubActionConfig::from([(
                    "message".to_owned(),
                    text("%loop.index%%loop.item%"),
                )])),
            ),
        ]))]);

        let health = health_of(vec![step("core.logic.loop", &[("body", body)])]);

        assert_eq!(health, vec![StepHealth::default()]);
    }
}

mod date_format {
    use super::*;
    use rstest::rstest;

    #[test]
    fn warns_on_formatted_time_text() {
        let producer = configured(&CoreTimeFormatRunner, &[("into_var", text("shown"))]);

        let health = health_of(vec![producer, hour_of("shown")]);

        assert_eq!(
            health[1],
            StepHealth {
                findings: vec![Finding::DateFormatOnNonDatetime("shown".to_owned())],
            }
        );
    }

    #[rstest]
    #[case::time_now(&CoreTimeNowRunner)]
    #[case::time_parse(&CoreTimeParseRunner)]
    fn raises_no_finding_on_captured_datetime(#[case] runner: &dyn SubActionRunner) {
        let producer = configured(runner, &[("into_var", text("shown"))]);

        let health = health_of(vec![producer, hour_of("shown")]);

        assert_eq!(health[1], StepHealth::default());
    }
}

mod time_pattern {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::format_step(&CoreTimeFormatRunner, vec![("format_string", text("qq"))])]
    #[case::parse_step(&CoreTimeParseRunner, vec![("format", text("qq"))])]
    #[case::custom_now_step(
        &CoreTimeNowRunner,
        vec![("format", text("custom")), ("custom_format_string", text("qq"))]
    )]
    fn unusable_reports_invalid_step_config(
        #[case] runner: &dyn SubActionRunner,
        #[case] overrides: Vec<(&str, Variant)>,
    ) {
        let placed = configured(runner, &overrides);
        let message = runner
            .validate_config(&placed.config)
            .expect_err("the fixture config is invalid")
            .into_config_problem();

        assert_eq!(
            health_of(vec![placed]),
            vec![StepHealth {
                findings: vec![Finding::InvalidStepConfig(message)],
            }]
        );
    }

    #[rstest]
    #[case::valid_format_step(
        &CoreTimeFormatRunner,
        vec![
            ("source", text("2024-01-15T00:00:00Z")),
            ("format_string", text("dd.MM.yyyy HH:mm")),
        ]
    )]
    #[case::valid_parse_step(&CoreTimeParseRunner, vec![("format", text("yyyy-MM-dd"))])]
    #[case::valid_custom_now_step(
        &CoreTimeNowRunner,
        vec![("format", text("custom")), ("custom_format_string", text("HH:mm"))]
    )]
    fn usable_raises_no_finding(
        #[case] runner: &dyn SubActionRunner,
        #[case] overrides: Vec<(&str, Variant)>,
    ) {
        assert_eq!(
            health_of(vec![configured(runner, &overrides)]),
            vec![StepHealth::default()]
        );
    }

    #[test]
    fn stale_custom_pattern_of_non_custom_now_step_raises_no_finding() {
        let overrides = [
            ("format", text("iso8601")),
            ("custom_format_string", text("qq")),
        ];

        assert_eq!(
            health_of(vec![configured(&CoreTimeNowRunner, &overrides)]),
            vec![StepHealth::default()]
        );
    }
}
