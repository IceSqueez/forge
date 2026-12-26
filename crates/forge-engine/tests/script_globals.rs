use std::sync::Arc;

use forge_engine::RuntimeScriptGlobals;
use forge_events::EventPublisher;
use forge_events::test_support::CapturingPublisher;
use forge_script::{GlobalDeletion, GlobalIncrement, ScriptError, ScriptGlobals};
use forge_storage::GlobalsRepo;
use forge_storage::test_support::MemoryGlobals;
use forge_types::{EventId, Variant};

const UNREADABLE: &str = "unreadable";

fn seeded(entries: &[(&str, Variant)]) -> Arc<MemoryGlobals> {
    let globals = MemoryGlobals::with(entries.iter().map(|(key, value)| (*key, value.clone())));
    Arc::new(globals.failing_reads_of(UNREADABLE))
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

fn port_over(globals: Arc<MemoryGlobals>) -> RuntimeScriptGlobals {
    RuntimeScriptGlobals::new(globals, Arc::new(CapturingPublisher::default()))
}

fn port_publishing_to(
    globals: &Arc<MemoryGlobals>,
    publisher: &Arc<CapturingPublisher>,
) -> RuntimeScriptGlobals {
    RuntimeScriptGlobals::new(
        Arc::clone(globals) as Arc<dyn GlobalsRepo>,
        Arc::clone(publisher) as Arc<dyn EventPublisher>,
    )
}

#[tokio::test]
async fn a_failed_write_comes_back_as_the_storage_error_it_was() {
    let port = port_over(seeded(&prior_state()));

    let refused = port.increment("ghost", 1, EventId::new()).await;

    assert!(
        matches!(refused, Err(ScriptError::Storage(_))),
        "{refused:?}"
    );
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
    let port = port_publishing_to(&globals, &publisher);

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
    let port = port_publishing_to(&globals, &publisher);

    let deleted = port.delete(UNREADABLE, EventId::new()).await;

    assert_eq!(deleted.unwrap(), GlobalDeletion::Deleted { previous: None });
    assert_eq!(globals.snapshot(UNREADABLE), None);
    let kinds: Vec<_> = publisher.events().into_iter().map(|e| e.kind).collect();
    assert_eq!(kinds, ["global.deleted"]);
}
