#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use crate::common;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_events::{Event, EventSubscription, EventsError};
use forge_runtime::FrozenRuntime;
use forge_storage::DataProvider;
use forge_types::{Queue, SubActionStep, Variant};
use serde_json::{Value, json};
use tempfile::TempDir;

const HANG_GUARD: Duration = Duration::from_secs(30);
const ACTION_ID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0AA";
const QUEUE_ID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0QQ";

struct Rig {
    bus: Arc<EventBus>,
    runtime: FrozenRuntime,
    _media: TempDir,
}

async fn rig() -> Rig {
    let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
        .await
        .into_parts();
    let dp: Arc<dyn DataProvider> = Arc::new(backend);
    let queue = Queue {
        id: QUEUE_ID.parse().unwrap(),
        name: "golden".to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::MIN,
    };
    dp.queue_repo().save(&queue).await.unwrap();
    dp.action_repo()
        .save(&forge_test_support::sequential_action(
            ACTION_ID.parse().unwrap(),
            "Golden run",
            queue.id,
            Vec::new(),
        ))
        .await
        .unwrap();

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let runtime = common::frozen_runtime(common::wiring_parts(dp, Arc::clone(&bus)).await).await;
    Rig {
        bus,
        runtime,
        _media: media,
    }
}

async fn collect(sub: &mut EventSubscription, kind: &str, count: usize) -> Vec<Event> {
    let mut seen = Vec::new();
    tokio::time::timeout(HANG_GUARD, async {
        while seen.len() < count {
            match sub.recv().await {
                Ok(event) if event.kind == kind => seen.push(event),
                Ok(_) | Err(EventsError::LaggingReceiver) => {}
                Err(e) => panic!("bus failed: {e:?}"),
            }
        }
    })
    .await
    .expect("the producer never emitted the pinned kind");
    seen
}

fn with_keys_sorted(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let sorted: BTreeMap<String, Value> = fields
                .into_iter()
                .map(|(key, value)| (key, with_keys_sorted(value)))
                .collect();
            Value::Object(sorted.into_iter().collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(with_keys_sorted).collect()),
        other => other,
    }
}

fn assert_matches_golden(events: &[Event], fixture: &str) {
    let mut emitted: Vec<Value> = events
        .iter()
        .map(|event| json!({ "source": event.source, "payload": event.payload }))
        .collect();
    emitted.sort_by_key(Value::to_string);
    let actual = format!(
        "{}\n",
        serde_json::to_string_pretty(&with_keys_sorted(Value::Array(emitted))).unwrap()
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/observability")
        .join(fixture);
    let golden = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        golden == actual,
        "{fixture} drifted:\n--- golden\n{golden}--- emitted\n{actual}"
    );
}

fn chat_step(entries: &[(&str, &str)]) -> SubActionStep {
    SubActionStep {
        kind_id: "twitch.chat.send_message".to_owned(),
        config: entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Variant::String((*value).to_owned())))
            .collect(),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

async fn run_quick_chat_sends(rig: &Rig) -> (Vec<Event>, Vec<Event>) {
    let mut requests = rig.bus.subscribe();
    let mut done = rig.bus.subscribe();
    for (step, label) in [
        (
            chat_step(&[
                ("message", "golden hello"),
                ("target", "twitch"),
                ("sender", "bot"),
            ]),
            "Say hello as bot",
        ),
        (
            chat_step(&[
                ("message", "golden kick"),
                ("target", "kick"),
                ("sender", "default"),
            ]),
            "Say hello on kick",
        ),
    ] {
        rig.runtime
            .action_engine
            .execute_quick_action(
                step,
                forge_engine::QuickActionOrigin {
                    builtin_id: "twitch".to_owned(),
                    label: label.to_owned(),
                },
                None,
            )
            .await
            .unwrap();
    }
    (
        collect(&mut requests, "chat.send.request", 2).await,
        collect(&mut done, "action.quick.done", 2).await,
    )
}

#[tokio::test]
async fn chat_send_request_matches_fixture() {
    let rig = rig().await;

    let (requests, _) = run_quick_chat_sends(&rig).await;

    assert_matches_golden(&requests, "chat.send.request.json");
}

#[tokio::test]
async fn quick_action_done_matches_fixture() {
    let rig = rig().await;

    let (_, done) = run_quick_chat_sends(&rig).await;

    assert_matches_golden(&done, "action.quick.done.json");
}
