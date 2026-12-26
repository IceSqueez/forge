use std::time::{Duration, Instant};

use forge_registry::{RunContext, SubActionRunner};
use forge_script::{Engine, EngineConfig, ForgeApi, ScriptError};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome};

use std::sync::Arc;

use forge_engine::RuntimeScriptGlobals;
use forge_events::{EventPublisher, EventSource};
use forge_script::{GlobalDeletion, GlobalIncrement, ScriptGlobals};
use forge_storage::GlobalsRepo;
use forge_types::{EventId, Variant};

use crate::test_support::MapGlobals;
use forge_events::test_support::CapturingPublisher;

fn seeded(entries: &[(&str, Variant)]) -> Arc<MapGlobals> {
    let globals = MapGlobals::with(entries.iter().map(|(key, value)| (*key, value.clone())));
    Arc::new(globals.failing_reads_of(UNREADABLE))
}
use crate::core_globals_delete::CoreGlobalsDeleteRunner;
use crate::core_globals_increment::CoreGlobalsIncrementRunner;
use crate::core_globals_set::CoreGlobalsSetRunner;
use forge_events::Event;

const UNREADABLE: &str = "unreadable";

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

fn mutations() -> [Mutation; 5] {
    [
        Mutation::Set {
            key: "score",
            raw: "42",
            literal: "42",
        },
        Mutation::Set {
            key: "fresh",
            raw: "hello",
            literal: r#""hello""#,
        },
        Mutation::Increment {
            key: "hits",
            delta: 3,
        },
        Mutation::Increment {
            key: "hits",
            delta: -12,
        },
        Mutation::Delete { key: "temp" },
    ]
}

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

#[tokio::test]
async fn a_script_and_a_sub_action_publish_the_same_kind_and_payload() {
    for mutation in mutations() {
        let (script, runner) = events_from_both_paths(mutation, EventId::new()).await;

        let shape = |events: &[Event]| -> Vec<(String, serde_json::Value)> {
            events
                .iter()
                .map(|event| (event.kind.clone(), event.payload.clone()))
                .collect()
        };
        assert_eq!(shape(&script).len(), 1, "{mutation:?}");
        assert_eq!(shape(&script), shape(&runner), "{mutation:?}");
    }
}

#[tokio::test]
async fn a_script_mutation_is_sourced_rhai_and_a_sub_action_mutation_core() {
    for mutation in mutations() {
        let (script, runner) = events_from_both_paths(mutation, EventId::new()).await;

        let sources = |events: &[Event]| events.iter().map(|e| e.source).collect::<Vec<_>>();
        assert_eq!(sources(&script), [EventSource::Rhai], "{mutation:?}");
        assert_eq!(sources(&runner), [EventSource::Core], "{mutation:?}");
    }
}

#[tokio::test]
async fn both_paths_publish_the_triggering_event_as_cause() {
    for mutation in mutations() {
        let cause = EventId::new();
        let (script, runner) = events_from_both_paths(mutation, cause).await;

        for event in script.iter().chain(&runner) {
            assert_eq!(event.caused_by, Some(cause), "{mutation:?}");
        }
    }
}

#[tokio::test]
async fn a_script_deleting_a_missing_key_returns_false_and_publishes_nothing() {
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
async fn a_sub_action_deleting_a_missing_key_succeeds_and_publishes_nothing() {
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

#[tokio::test]
async fn the_script_port_hands_a_failed_write_back_as_the_storage_error_it_was() {
    let port = port_over(seeded(&prior_state()));

    let refused = port.increment("ghost", 1, EventId::new()).await;

    assert!(
        matches!(refused, Err(ScriptError::Storage(_))),
        "{refused:?}"
    );
}

fn port_over(globals: Arc<MapGlobals>) -> RuntimeScriptGlobals {
    RuntimeScriptGlobals::new(globals, Arc::new(CapturingPublisher::default()))
}

#[tokio::test]
async fn each_mutation_reports_the_value_it_replaced() {
    let prior = prior_state();
    let port = port_over(seeded(&prior));
    let cause = EventId::new();

    let replaced = port.set("score", Variant::Int(42), false, cause).await;
    let incremented = port.increment("hits", 3, cause).await;
    let deleted = port.delete("temp", cause).await;

    assert_eq!(replaced.unwrap(), Some(prior[0].1.clone()));
    assert_eq!(
        incremented.unwrap(),
        GlobalIncrement {
            previous: Some(Variant::Int(10)),
            current: Variant::Int(13),
        }
    );
    assert_eq!(
        deleted.unwrap(),
        GlobalDeletion::Deleted {
            previous: Some(Variant::Float(2.5)),
        }
    );
}

#[tokio::test]
async fn setting_a_new_key_reports_no_previous_value() {
    let port = port_over(seeded(&[]));

    let replaced = port
        .set("fresh", Variant::Bool(true), false, EventId::new())
        .await;

    assert_eq!(replaced.unwrap(), None);
}

#[tokio::test]
async fn an_unreadable_previous_value_does_not_block_set() {
    let globals = seeded(&[(UNREADABLE, Variant::Int(1))]);
    let publisher = Arc::new(CapturingPublisher::default());
    let port = RuntimeScriptGlobals::new(
        Arc::clone(&globals) as Arc<dyn GlobalsRepo>,
        Arc::clone(&publisher) as Arc<dyn EventPublisher>,
    );

    let replaced = port
        .set(UNREADABLE, Variant::Int(7), false, EventId::new())
        .await;

    assert_eq!(replaced.unwrap(), None);
    assert_eq!(globals.snapshot(UNREADABLE), Some(Variant::Int(7)));
    let payloads: Vec<_> = publisher.events().into_iter().map(|e| e.payload).collect();
    assert_eq!(
        payloads,
        [serde_json::json!({ "key": UNREADABLE, "new_value": 7, "prev_value": null })]
    );
}

#[tokio::test]
async fn an_unreadable_previous_value_does_not_block_delete() {
    let globals = seeded(&[(UNREADABLE, Variant::Int(1))]);
    let publisher = Arc::new(CapturingPublisher::default());
    let port = RuntimeScriptGlobals::new(
        Arc::clone(&globals) as Arc<dyn GlobalsRepo>,
        Arc::clone(&publisher) as Arc<dyn EventPublisher>,
    );

    let deleted = port.delete(UNREADABLE, EventId::new()).await;

    assert_eq!(deleted.unwrap(), GlobalDeletion::Deleted { previous: None });
    assert_eq!(globals.snapshot(UNREADABLE), None);
    let kinds: Vec<_> = publisher.events().into_iter().map(|e| e.kind).collect();
    assert_eq!(kinds, ["global.deleted"]);
}
