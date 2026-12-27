#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use crate::common;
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
use forge_runtime::RuntimeWiring;
use forge_storage::DataProvider;
use forge_storage_sqlite::SqliteBackend;
use forge_types::{
    ActionId, ArgStack, PermissionRung, Queue, QueueId, SubActionOutcome, SubActionStep,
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

    fn default_config(&self) -> forge_types::SubActionConfig {
        let mut c = BTreeMap::new();
        c.insert("a".to_owned(), Variant::Int(1));
        c.insert("b".to_owned(), Variant::Int(2));
        c
    }

    fn config_fields(&self) -> Vec<FormField> {
        Vec::new()
    }

    fn validate_config(&self, _: &forge_types::SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }

    async fn execute(
        &self,
        config: &forge_types::SubActionConfig,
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
async fn step_runner_sees_merged_default_with_override() {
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
