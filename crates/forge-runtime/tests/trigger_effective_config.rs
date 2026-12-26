#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod common;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::register_core_triggers;
use forge_events::EventSubscription;
use forge_events::{Event, EventSource};
use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, SubActionCategory, SubActionRunner,
};
use forge_runtime::{FrozenRuntime, RuntimeWiring};
use forge_storage::DataProvider;
use forge_storage_sqlite::SqliteBackend;
use forge_types::{
    Action, ActionId, ArgStack, PermissionRung, Queue, QueueId, SubActionOutcome, SubActionStep,
    SubActionTelemetry, TriggerInstance, TriggerInstanceId, Variant,
};
use serde_json::json;
use tempfile::TempDir;
use time::OffsetDateTime;

async fn make_backend() -> (Arc<SqliteBackend>, TempDir) {
    let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
        .await
        .into_parts();
    (Arc::new(backend), media)
}

fn make_queue(id: QueueId) -> Queue {
    Queue {
        id,
        name: "test".into(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::new(8).unwrap(),
    }
}

fn log_action(id: ActionId, queue_id: QueueId) -> Action {
    forge_test_support::sequential_action(
        id,
        "e2e-log-action",
        queue_id,
        vec![common::log_write_step("e2e-ok")],
    )
}

fn custom_instance(event_name: &str) -> TriggerInstance {
    let mut overrides = BTreeMap::new();
    overrides.insert(
        "event_name".to_owned(),
        Variant::String(event_name.to_owned()),
    );
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: "script.event.custom".to_owned(),
        name: event_name.to_owned(),
        overrides,
        enabled: true,
        user_defined: true,
        platform_scope: Default::default(),
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::Everyone,
    }
}

async fn runtime_with_core_steps(dp: Arc<dyn DataProvider>, bus: Arc<EventBus>) -> FrozenRuntime {
    let mut wiring = RuntimeWiring::new(common::wiring_parts(dp, bus).await);
    wiring.register_core_sub_actions().unwrap();
    register_core_triggers(wiring.triggers_mut()).unwrap();
    wiring.freeze().await
}

async fn collect_kind(sub: &mut EventSubscription, target: &str) -> Option<Event> {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match sub.recv().await {
                Ok(ev) if ev.kind == target => return Some(ev),
                Ok(_) | Err(forge_events::EventsError::LaggingReceiver) => {}
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
}

struct RecordingRunner {
    captured: Arc<Mutex<Option<BTreeMap<String, Variant>>>>,
}

impl StepCatalogEntry for RecordingRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        "Recording"
    }
    fn summary(&self) -> &str {
        ""
    }
    fn search_text(&self) -> &str {
        ""
    }
    fn icon_name(&self) -> &str {
        ""
    }
}

#[async_trait]
impl SubActionRunner for RecordingRunner {
    fn id(&self) -> &str {
        "test.record"
    }

    fn default_config(&self) -> forge_registry::SubActionConfig {
        let mut c = BTreeMap::new();
        c.insert("a".to_owned(), Variant::Int(1));
        c.insert("b".to_owned(), Variant::Int(2));
        c
    }

    fn config_fields(&self) -> Vec<FormField> {
        Vec::new()
    }

    fn validate_config(&self, _: &forge_registry::SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }

    async fn execute(
        &self,
        config: &forge_registry::SubActionConfig,
        _ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        *self.captured.lock().unwrap() = Some(config.clone());
        (
            SubActionTelemetry {
                args_in: ::std::collections::BTreeMap::new(),
                produced: ::std::collections::BTreeMap::new(),
                position: forge_types::StepPosition::TopLevel(0),
                kind: "test.record".to_owned(),
                started_at: OffsetDateTime::now_utc(),
                duration_ms: 0,
                outcome: SubActionOutcome::Success,
            },
            None,
        )
    }
}

#[tokio::test]
async fn trigger_evaluator_applies_effective_config_overrides() {
    let (backend, _media) = make_backend().await;
    let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;

    let q_id = QueueId::new();
    let a_id = ActionId::new();

    dp.queue_repo().save(&make_queue(q_id)).await.unwrap();
    dp.action_repo()
        .save(&log_action(a_id, q_id))
        .await
        .unwrap();

    let instance = custom_instance("premium_event");
    dp.trigger_instance_repo().save(&instance).await.unwrap();
    dp.trigger_instance_repo()
        .link_action(a_id, instance.id)
        .await
        .unwrap();

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let mut sub = bus.subscribe();
    let _runtime = runtime_with_core_steps(Arc::clone(&dp), Arc::clone(&bus)).await;

    bus.publish(Event::new(
        EventSource::Server,
        "custom.premium_event",
        json!({}),
    ));

    let done = collect_kind(&mut sub, "action.done").await;
    assert!(
        done.is_some(),
        "action.done must fire: effective_config must carry the premium_event override \
         so matches_trigger returns true"
    );

    bus.publish(Event::new(
        EventSource::Server,
        "custom.basic_event",
        json!({}),
    ));
    let matching = Event::new(EventSource::Server, "custom.premium_event", json!({}));
    let matching_id = matching.id;
    bus.publish(matching);

    let next = collect_kind(&mut sub, "action.start").await;
    assert_eq!(
        next.and_then(|started| started.caused_by),
        Some(matching_id),
        "the action must not start for basic_event: effective_config holds \
         event_name=premium_event so matches_trigger must return false for basic_event"
    );
}

#[tokio::test]
async fn sub_action_runner_sees_merged_default_and_override() {
    let (backend, _media) = make_backend().await;
    let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;

    let q_id = QueueId::new();
    let a_id = ActionId::new();
    let captured: Arc<Mutex<Option<BTreeMap<String, Variant>>>> = Arc::new(Mutex::new(None));

    let action = forge_test_support::sequential_action(
        a_id,
        "recording-action",
        q_id,
        vec![SubActionStep {
            kind_id: "test.record".to_owned(),
            config: {
                let mut c = BTreeMap::new();
                c.insert("a".to_owned(), Variant::Int(99));
                c
            },
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }],
    );

    dp.queue_repo().save(&make_queue(q_id)).await.unwrap();
    dp.action_repo().save(&action).await.unwrap();

    let instance = custom_instance("go");
    dp.trigger_instance_repo().save(&instance).await.unwrap();
    dp.trigger_instance_repo()
        .link_action(a_id, instance.id)
        .await
        .unwrap();

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let mut sub = bus.subscribe();
    let mut wiring =
        RuntimeWiring::new(common::wiring_parts(Arc::clone(&dp), Arc::clone(&bus)).await);
    wiring
        .sub_actions_mut()
        .register(Box::new(RecordingRunner {
            captured: Arc::clone(&captured),
        }))
        .unwrap();
    register_core_triggers(wiring.triggers_mut()).unwrap();
    let _runtime = wiring.freeze().await;

    bus.publish(Event::new(EventSource::Server, "custom.go", json!({})));

    let done = collect_kind(&mut sub, "action.done").await;
    assert!(
        done.is_some(),
        "action.done must fire when custom.go is published and the instance is linked"
    );

    let config = captured
        .lock()
        .unwrap()
        .clone()
        .expect("RecordingRunner must have been called");

    assert_eq!(
        config.get("a"),
        Some(&Variant::Int(99)),
        "key 'a' must reflect the SubActionStep override (99), not the runner default (1)"
    );
    assert_eq!(
        config.get("b"),
        Some(&Variant::Int(2)),
        "key 'b' must be inherited from RecordingRunner::default_config because it is absent from the step config"
    );
}

#[tokio::test]
async fn an_instance_without_a_link_row_dispatches_nothing() {
    let (backend, _media) = make_backend().await;
    let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;

    let q_id = QueueId::new();
    let a_id = ActionId::new();

    dp.queue_repo().save(&make_queue(q_id)).await.unwrap();
    dp.action_repo()
        .save(&log_action(a_id, q_id))
        .await
        .unwrap();

    let instance = custom_instance("go");
    dp.trigger_instance_repo().save(&instance).await.unwrap();
    let linked = custom_instance("linked");
    dp.trigger_instance_repo().save(&linked).await.unwrap();
    dp.trigger_instance_repo()
        .link_action(a_id, linked.id)
        .await
        .unwrap();

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let mut sub = bus.subscribe();
    let _runtime = runtime_with_core_steps(Arc::clone(&dp), Arc::clone(&bus)).await;

    bus.publish(Event::new(EventSource::Server, "custom.go", json!({})));
    let linked_event = Event::new(EventSource::Server, "custom.linked", json!({}));
    let linked_id = linked_event.id;
    bus.publish(linked_event);

    let next = collect_kind(&mut sub, "action.start").await;
    assert_eq!(
        next.and_then(|started| started.caused_by),
        Some(linked_id),
        "the action must not start for custom.go: the join table has no link_action row \
         for it, so the evaluator dispatches nothing"
    );
}
