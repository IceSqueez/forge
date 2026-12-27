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

mod failed_write {
    use super::*;

    #[tokio::test]
    async fn returns_storage_error() {
        let port = port_over(seeded(&prior_state()));

        let refused = port.increment("ghost", 1, EventId::new()).await;

        assert!(
            matches!(refused, Err(ScriptError::Storage(_))),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn publishes_nothing() {
        let globals = seeded(&prior_state());
        let publisher = Arc::new(CapturingPublisher::default());
        let port = port_publishing_to(&globals, &publisher);

        let refused = port.increment("ghost", 1, EventId::new()).await;

        assert_eq!(
            (refused.is_err(), publisher.events().len()),
            (true, 0),
            "{:?}",
            publisher.events()
        );
    }
}

mod replaced_value {
    use super::*;

    #[tokio::test]
    async fn set_reports_previous_value() {
        let prior = prior_state();
        let port = port_over(seeded(&prior));

        let replaced = port
            .set("score", Variant::Int(42), false, EventId::new())
            .await;

        assert_eq!(replaced.unwrap(), Some(prior[0].1.clone()));
    }

    #[tokio::test]
    async fn set_of_new_key_reports_none() {
        let port = port_over(seeded(&[]));

        let replaced = port
            .set("fresh", Variant::Bool(true), false, EventId::new())
            .await;

        assert_eq!(replaced.unwrap(), None);
    }

    #[tokio::test]
    async fn increment_reports_previous_with_current() {
        let port = port_over(seeded(&prior_state()));

        let incremented = port.increment("hits", 3, EventId::new()).await;

        assert_eq!(
            incremented.unwrap(),
            GlobalIncrement {
                previous: Some(Variant::Int(10)),
                current: Variant::Int(13),
            }
        );
    }

    #[tokio::test]
    async fn delete_reports_previous_value() {
        let port = port_over(seeded(&prior_state()));

        let deleted = port.delete("temp", EventId::new()).await;

        assert_eq!(
            deleted.unwrap(),
            GlobalDeletion::Deleted {
                previous: Some(Variant::Float(2.5)),
            }
        );
    }
}

mod unreadable_previous_value {
    use super::*;

    #[tokio::test]
    async fn does_not_block_set() {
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
    async fn does_not_block_delete() {
        let globals = seeded(&[(UNREADABLE, Variant::Int(1))]);
        let publisher = Arc::new(CapturingPublisher::default());
        let port = port_publishing_to(&globals, &publisher);

        let deleted = port.delete(UNREADABLE, EventId::new()).await;

        assert_eq!(deleted.unwrap(), GlobalDeletion::Deleted { previous: None });
        assert_eq!(globals.snapshot(UNREADABLE), None);
        let kinds: Vec<_> = publisher.events().into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["global.deleted"]);
    }
}
