use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_engine::RuntimeScriptGlobals;
use forge_events::test_support::CapturingPublisher;
use forge_events::{Event, EventPublisher, EventSource};
use forge_registry::{RunContext, SubActionRunner};
use forge_script::{Engine, EngineConfig, ForgeApi, ScriptError};
use forge_storage::GlobalsRepo;
use forge_types::{ArgStack, EventId, SubActionConfig, SubActionOutcome, Variant};
use rstest::rstest;

use crate::core_globals_delete::CoreGlobalsDeleteRunner;
use crate::core_globals_increment::CoreGlobalsIncrementRunner;
use crate::core_globals_set::CoreGlobalsSetRunner;
use crate::test_support::MapGlobals;

fn seeded(entries: &[(&str, Variant)]) -> Arc<MapGlobals> {
    Arc::new(MapGlobals::with(
        entries.iter().map(|(key, value)| (*key, value.clone())),
    ))
}

#[derive(Clone, Copy, Debug)]
enum Mutation {
    Set {
        key: &'static str,
        raw: &'static str,
        literal: &'static str,
    },
    Increment {
        key: &'static str,
        delta: i64,
    },
    Delete {
        key: &'static str,
    },
}

impl Mutation {
    fn script(self) -> String {
        match self {
            Mutation::Set { key, literal, .. } => {
                format!(r#"forge::globals::set("{key}", {literal}, false)"#)
            }
            Mutation::Increment { key, delta } => {
                format!(r#"forge::globals::incr("{key}", {delta})"#)
            }
            Mutation::Delete { key } => format!(r#"forge::globals::del("{key}")"#),
        }
    }

    async fn run_as_sub_action(
        self,
        globals: Arc<dyn GlobalsRepo>,
        publisher: &CapturingPublisher,
        cause: EventId,
    ) -> SubActionOutcome {
        let mut config = SubActionConfig::new();
        let runner: Box<dyn SubActionRunner> = match self {
            Mutation::Set { key, raw, .. } => {
                config.insert("name".to_owned(), Variant::String(key.to_owned()));
                config.insert("value".to_owned(), Variant::String(raw.to_owned()));
                Box::new(CoreGlobalsSetRunner::new(globals))
            }
            Mutation::Increment { key, delta } => {
                config.insert("name".to_owned(), Variant::String(key.to_owned()));
                config.insert("amount".to_owned(), Variant::Int(delta));
                Box::new(CoreGlobalsIncrementRunner::new(globals))
            }
            Mutation::Delete { key } => {
                config.insert("name".to_owned(), Variant::String(key.to_owned()));
                Box::new(CoreGlobalsDeleteRunner::new(globals))
            }
        };
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, cause, publisher);
        runner.execute(&config, &ctx).await.0.outcome
    }

    async fn run_as_script(
        self,
        globals: Arc<dyn GlobalsRepo>,
        publisher: Arc<CapturingPublisher>,
        cause: EventId,
    ) -> Result<Option<bool>, ScriptError> {
        let port =
            RuntimeScriptGlobals::new(globals, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
        let api = ForgeApi::new(
            publisher,
            Arc::new(port),
            cause,
            Instant::now() + Duration::from_secs(30),
        );
        let engine = Engine::new(forge_script::EngineSetup {
            config: EngineConfig {
                wall_time_ms: 30_000,
                ..EngineConfig::default()
            },
            api: Some(api),
            ..forge_script::EngineSetup::default()
        });
        let script = self.script();
        tokio::task::spawn_blocking(move || {
            engine
                .eval_script(&script)
                .map(|value| value.as_bool().ok())
        })
        .await
        .unwrap()
    }
}

fn prior_state() -> Vec<(&'static str, Variant)> {
    vec![
        (
            "score",
            Variant::Array(vec![Variant::Int(1), Variant::String("a".to_owned())]),
        ),
        ("hits", Variant::Int(10)),
        ("temp", Variant::Float(2.5)),
    ]
}

const SET_EXISTING: Mutation = Mutation::Set {
    key: "score",
    raw: "42",
    literal: "42",
};
const SET_FRESH: Mutation = Mutation::Set {
    key: "fresh",
    raw: "hello",
    literal: r#""hello""#,
};
const INCREMENT_UP: Mutation = Mutation::Increment {
    key: "hits",
    delta: 3,
};
const INCREMENT_BELOW_ZERO: Mutation = Mutation::Increment {
    key: "hits",
    delta: -12,
};
const DELETE: Mutation = Mutation::Delete { key: "temp" };

async fn events_from_both_paths(mutation: Mutation, cause: EventId) -> (Vec<Event>, Vec<Event>) {
    let script_publisher = Arc::new(CapturingPublisher::default());
    let script = mutation
        .run_as_script(seeded(&prior_state()), Arc::clone(&script_publisher), cause)
        .await;
    assert!(script.is_ok(), "{mutation:?}: {script:?}");

    let runner_publisher = CapturingPublisher::default();
    let outcome = mutation
        .run_as_sub_action(seeded(&prior_state()), &runner_publisher, cause)
        .await;
    assert!(
        matches!(outcome, SubActionOutcome::Success),
        "{mutation:?}: {outcome:?}"
    );

    (script_publisher.events(), runner_publisher.events())
}

#[rstest]
#[case::set_existing(SET_EXISTING)]
#[case::set_fresh(SET_FRESH)]
#[case::increment_up(INCREMENT_UP)]
#[case::increment_below_zero(INCREMENT_BELOW_ZERO)]
#[case::delete(DELETE)]
#[tokio::test]
async fn both_paths_publish_same_kind_and_payload(#[case] mutation: Mutation) {
    let (script, runner) = events_from_both_paths(mutation, EventId::new()).await;

    let shape = |events: &[Event]| -> Vec<(String, serde_json::Value)> {
        events
            .iter()
            .map(|event| (event.kind.clone(), event.payload.clone()))
            .collect()
    };
    assert_eq!(shape(&script).len(), 1);
    assert_eq!(shape(&script), shape(&runner));
}

#[rstest]
#[case::set_existing(SET_EXISTING)]
#[case::set_fresh(SET_FRESH)]
#[case::increment_up(INCREMENT_UP)]
#[case::increment_below_zero(INCREMENT_BELOW_ZERO)]
#[case::delete(DELETE)]
#[tokio::test]
async fn script_path_publishes_rhai_source(#[case] mutation: Mutation) {
    let (script, _) = events_from_both_paths(mutation, EventId::new()).await;

    let sources: Vec<_> = script.iter().map(|e| e.source).collect();
    assert_eq!(sources, [EventSource::Rhai]);
}

#[rstest]
#[case::set_existing(SET_EXISTING)]
#[case::set_fresh(SET_FRESH)]
#[case::increment_up(INCREMENT_UP)]
#[case::increment_below_zero(INCREMENT_BELOW_ZERO)]
#[case::delete(DELETE)]
#[tokio::test]
async fn sub_action_path_publishes_core_source(#[case] mutation: Mutation) {
    let (_, runner) = events_from_both_paths(mutation, EventId::new()).await;

    let sources: Vec<_> = runner.iter().map(|e| e.source).collect();
    assert_eq!(sources, [EventSource::Core]);
}

#[rstest]
#[case::set_existing(SET_EXISTING)]
#[case::set_fresh(SET_FRESH)]
#[case::increment_up(INCREMENT_UP)]
#[case::increment_below_zero(INCREMENT_BELOW_ZERO)]
#[case::delete(DELETE)]
#[tokio::test]
async fn both_paths_publish_triggering_event_as_cause(#[case] mutation: Mutation) {
    let cause = EventId::new();
    let (script, runner) = events_from_both_paths(mutation, cause).await;

    for event in script.iter().chain(&runner) {
        assert_eq!(event.caused_by, Some(cause));
    }
}

#[tokio::test]
async fn script_delete_of_missing_key_returns_false_without_publishing() {
    let publisher = Arc::new(CapturingPublisher::default());

    let deleted = Mutation::Delete { key: "ghost" }
        .run_as_script(
            seeded(&prior_state()),
            Arc::clone(&publisher),
            EventId::new(),
        )
        .await
        .unwrap();

    assert_eq!(deleted, Some(false));
    assert!(publisher.events().is_empty(), "{:?}", publisher.events());
}

#[tokio::test]
async fn sub_action_delete_of_missing_key_succeeds_without_publishing() {
    let publisher = CapturingPublisher::default();

    let outcome = Mutation::Delete { key: "ghost" }
        .run_as_sub_action(seeded(&prior_state()), &publisher, EventId::new())
        .await;

    assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
    assert!(publisher.events().is_empty(), "{:?}", publisher.events());
}

#[tokio::test]
async fn a_failed_script_increment_raises_and_publishes_nothing() {
    let publisher = Arc::new(CapturingPublisher::default());

    let result = Mutation::Increment {
        key: "ghost",
        delta: 1,
    }
    .run_as_script(
        seeded(&prior_state()),
        Arc::clone(&publisher),
        EventId::new(),
    )
    .await;

    assert!(
        matches!(result, Err(ScriptError::Runtime { .. })),
        "{result:?}"
    );
    assert!(publisher.events().is_empty(), "{:?}", publisher.events());
}
