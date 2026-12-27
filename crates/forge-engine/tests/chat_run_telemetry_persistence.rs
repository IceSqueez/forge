#![expect(clippy::unwrap_used, reason = "test fixtures")]
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_bus::EventBus;
use forge_engine::{ActionCancelRegistry, Catalog, ExecutionRequest, spawn_action_engine};
use forge_events::{DeliveryLane, Event, EventSource};
use forge_registry::{
    EventFilter, KindPlatformContract, SubActionRegistry, TriggerCatalogEntry, TriggerCategory,
    TriggerKindDescriptor, TriggerRegistry,
};
use forge_storage::MockActionRepo;
use forge_storage::MockHistoryRepo;
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::{CatalogRevision, EventLogRepo, StorageError};
use forge_types::{Action, ActionId, ArgStack, EventId, ExecutionMetadata, QueueId, TriggerConfig};

const CHAT_KIND: &str = "twitch.channel.chat.message";
const RUN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);

struct ChatDescriptor;

impl TriggerCatalogEntry for ChatDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Chat
    }

    fn label(&self) -> &str {
        ""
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

impl TriggerKindDescriptor for ChatDescriptor {
    fn id(&self) -> &str {
        CHAT_KIND
    }
    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::Universal
    }
    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Twitch),
            kind_prefix: Some(CHAT_KIND.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }
    fn delivery_lane(&self) -> DeliveryLane {
        DeliveryLane::Bulk
    }
}

#[derive(Default)]
struct StoredEvents(Mutex<Vec<Event>>);

#[async_trait]
impl EventLogRepo for StoredEvents {
    async fn insert_batch(&self, events: &[std::sync::Arc<Event>]) -> Result<(), StorageError> {
        for event in events {
            let event: &Event = event;
            self.0.lock().unwrap().push(event.clone());
        }
        Ok(())
    }
    async fn get(&self, _: EventId) -> Result<Option<Event>, StorageError> {
        Ok(None)
    }
    async fn recent_since(&self, _: usize, _: Option<EventId>) -> Result<Vec<Event>, StorageError> {
        Ok(Vec::new())
    }

    async fn events_of_kinds_since(
        &self,
        _: &[String],
        _: time::OffsetDateTime,
    ) -> Result<Vec<Event>, StorageError> {
        Ok(Vec::new())
    }
}

fn empty_action() -> Action {
    forge_test_support::sequential_action(ActionId::new(), "greet", QueueId::new(), Vec::new())
}

struct Persisted {
    event_log: Vec<(String, Option<EventId>)>,
    run_triggers: Vec<EventId>,
}

async fn run_for(roots: &[&Event]) -> Persisted {
    let action = empty_action();
    let listed = vec![action.clone()];
    let mut actions = MockActionRepo::new();
    actions.expect_list().returning(move || Ok(listed.clone()));
    let served = action.clone();
    actions
        .expect_get()
        .returning(move |_| Ok(Some(served.clone())));
    actions.expect_record_executions().returning(|_| Ok(()));

    let run_triggers = Arc::new(Mutex::new(Vec::new()));
    let saved = Arc::clone(&run_triggers);
    let mut history = MockHistoryRepo::new();
    history.expect_save_batch().returning(move |contexts| {
        saved
            .lock()
            .unwrap()
            .extend(contexts.iter().filter_map(|ctx| match ctx.metadata {
                ExecutionMetadata::Trigger { event_id, .. }
                | ExecutionMetadata::Scheduled { event_id, .. }
                | ExecutionMetadata::Rehearsal { event_id, .. } => Some(event_id),
                ExecutionMetadata::QuickAction { .. } => None,
            }));
        Ok(())
    });

    let mut instances = MockTriggerInstanceRepo::new();
    instances.expect_list_for_action().returning(|_| Ok(vec![]));
    instances
        .expect_instances_by_action()
        .returning(|| Ok(Default::default()));
    let actions = Arc::new(actions);
    let catalog = Catalog::new(
        Arc::clone(&actions) as _,
        Arc::new(instances),
        CatalogRevision::new(),
    );

    let event_log = Arc::new(StoredEvents::default());
    let bus = EventBus::new(
        Arc::clone(&event_log) as Arc<dyn EventLogRepo>,
        forge_bus::EventBusConfig::default(),
    );
    let mut triggers = TriggerRegistry::new();
    triggers.register(Box::new(ChatDescriptor)).unwrap();
    bus.declare_lanes(&triggers);
    EventBus::spawn_flush_task(Arc::clone(&bus));
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog,
        actions,
        history: Arc::new(history),
        sub_action_registry: Arc::new(SubActionRegistry::new()),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });

    let mut observer = bus.subscribe();
    for root in roots {
        bus.publish((*root).clone());
        engine
            .dispatch(ExecutionRequest {
                action_id: action.id,
                trigger_event_id: root.id,
                trigger_kind: None,
                manual_test: false,
                initial_args: ArgStack::new(),
            })
            .await
            .unwrap();
    }
    let mut done = 0;
    while done < roots.len() {
        let event = tokio::time::timeout(RUN_DEADLINE, observer.recv())
            .await
            .unwrap()
            .unwrap();
        done += usize::from(event.kind == "action.done");
    }
    bus.shutdown();
    bus.await_flush().await;

    let event_log = event_log
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|event| (event.kind.clone(), event.caused_by))
        .collect();
    let run_triggers = run_triggers.lock().unwrap().clone();
    Persisted {
        event_log,
        run_triggers,
    }
}

fn chat() -> Event {
    Event::new(EventSource::Twitch, CHAT_KIND, serde_json::Value::Null)
}

fn follow() -> Event {
    Event::new(
        EventSource::Twitch,
        "twitch.channel.follow",
        serde_json::Value::Null,
    )
}

fn rows_of(persisted: &Persisted, wanted: &str) -> Vec<Option<EventId>> {
    persisted
        .event_log
        .iter()
        .filter(|(kind, _)| kind == wanted)
        .map(|(_, cause)| *cause)
        .collect()
}

mod chat_run {
    use super::*;

    #[tokio::test]
    async fn stores_no_start_rows() {
        let persisted = run_for(&[&chat()]).await;

        assert!(rows_of(&persisted, "action.start").is_empty());
    }

    #[tokio::test]
    async fn stores_no_done_rows() {
        let persisted = run_for(&[&chat()]).await;

        assert!(rows_of(&persisted, "action.done").is_empty());
    }

    #[tokio::test]
    async fn stores_its_chat_message() {
        let persisted = run_for(&[&chat()]).await;

        assert_eq!(rows_of(&persisted, CHAT_KIND).len(), 1);
    }

    #[tokio::test]
    async fn stores_its_run_history() {
        let chat = chat();

        let persisted = run_for(&[&chat]).await;

        assert_eq!(persisted.run_triggers, vec![chat.id]);
    }
}

mod follow_run {
    use super::*;

    #[tokio::test]
    async fn stores_start_row_caused_by_follow() {
        let follow = follow();

        let persisted = run_for(&[&follow]).await;

        assert_eq!(rows_of(&persisted, "action.start"), vec![Some(follow.id)]);
    }

    #[tokio::test]
    async fn stores_done_row() {
        let persisted = run_for(&[&follow()]).await;

        assert_eq!(rows_of(&persisted, "action.done").len(), 1);
    }
}
