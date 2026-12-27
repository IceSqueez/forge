#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{
    ActionCancelRegistry, Catalog, QueueAdmission, QueueMode, QueueScheduler, SchedulerRequest,
    ScriptApiDeps, ScriptCatalog, TimerSchedule, spawn_action_engine,
};
use forge_events::{Event, EventSubscription, EventsError};
use forge_registry::SubActionRegistry;
use forge_storage::{DataProvider, MockHistoryRepo, ScriptRecord};
use forge_types::{ArgStack, EventId, Queue, ScriptContract, TriggerConfig, Variant};
use serde_json::{Value, json};
use time::OffsetDateTime;

const HANG_GUARD: Duration = Duration::from_secs(30);
const ACTION_ID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0AA";
const QUEUE_ID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0QQ";
const SCRIPT_ID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0SS";
const TRIGGER_ID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0TT";

fn null_bus() -> Arc<EventBus> {
    EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    )
}

async fn collect(sub: &mut EventSubscription, kind: &str) -> Event {
    tokio::time::timeout(HANG_GUARD, async {
        loop {
            match sub.recv().await {
                Ok(event) if event.kind == kind => return event,
                Ok(_) | Err(EventsError::LaggingReceiver) => {}
                Err(e) => panic!("bus failed: {e:?}"),
            }
        }
    })
    .await
    .expect("the producer never emitted the pinned kind")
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

fn assert_matches_golden(event: &Event, fixture: &str) {
    let emitted = json!([{ "source": event.source, "payload": event.payload }]);
    let actual = format!(
        "{}\n",
        serde_json::to_string_pretty(&with_keys_sorted(emitted)).unwrap()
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

#[tokio::test]
async fn paused_queue_skip_matches_fixture() {
    let (backend, _media) = forge_storage_sqlite::test_support::sandboxed_backend()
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
    let bus = null_bus();
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: Catalog::new(
            dp.action_repo(),
            dp.trigger_instance_repo(),
            dp.catalog_revision(),
        ),
        actions: dp.action_repo(),
        history: Arc::new(MockHistoryRepo::new()),
        sub_action_registry: Arc::new(SubActionRegistry::new()),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    let scheduler = QueueScheduler::spawn(engine, Arc::clone(&bus), vec![queue.clone()]);
    let mut sub = bus.subscribe();
    scheduler
        .set_mode(queue.id, QueueMode::PAUSED)
        .await
        .unwrap();

    scheduler
        .dispatch(SchedulerRequest {
            queue_id: queue.id,
            action_id: ACTION_ID.parse().unwrap(),
            trigger_event_id: EventId::new(),
            trigger_kind: None,
            manual_test: false,
            initial_args: ArgStack::new(),
            admission: QueueAdmission::default(),
        })
        .unwrap();

    assert_matches_golden(
        &collect(&mut sub, "action.skipped").await,
        "action.skipped.json",
    );
}

#[tokio::test]
async fn script_reload_matches_fixture() {
    let bus = null_bus();
    let mut sub = bus.subscribe();
    let stamp = OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap();

    ScriptCatalog::new(ScriptApiDeps::default())
        .reload(
            ScriptRecord {
                id: serde_json::from_value(json!(SCRIPT_ID)).unwrap(),
                name: "golden_script".to_owned(),
                body: "let x = 1;".to_owned(),
                contract: ScriptContract::default(),
                enabled: true,
                created_at: stamp,
                last_modified: stamp,
            },
            &bus,
        )
        .await
        .unwrap();

    assert_matches_golden(
        &collect(&mut sub, "script.reloaded").await,
        "script.reloaded.json",
    );
}

#[test]
fn timer_tick_matches_fixture() {
    let mut overrides = TriggerConfig::new();
    overrides.insert("interval_minutes".to_owned(), Variant::Int(15));
    let schedule = TimerSchedule::from_config(&overrides);

    let tick = schedule.tick_event(TRIGGER_ID.parse().unwrap(), 7);

    assert_matches_golden(&tick, "timer.tick.json");
}
