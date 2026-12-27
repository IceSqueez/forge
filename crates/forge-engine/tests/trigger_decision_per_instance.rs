#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{
    ActionCancelRegistry, ActionEngineParts, Catalog, EngineTunables, QueueScheduler,
    TriggerEvaluatorHandle, spawn_action_engine, spawn_trigger_evaluator,
};
use forge_events::{Event, EventSource, EventSubscription, EventsError};
use forge_platform_core::ChatEchoBounds;
use forge_registry::{
    ChatTriggerFamily, EventFilter, KindPlatformContract, SubActionRegistry, TriggerCatalogEntry,
    TriggerCategory, TriggerKindDescriptor, TriggerRegistry,
};
use forge_storage::DataProvider;
use forge_storage_sqlite::SqliteBackend;
use forge_storage_sqlite::test_support::{Sandboxed, sandboxed_backend};
use forge_types::{
    ActionId, ArgStack, AuthorAccount, ChatPayload, ChatSegment, ModerationMarks, PermissionRung,
    PlatformId, Queue, QueueId, TriggerConfig, TriggerInstance, TriggerInstanceId,
};
use serde_json::json;

const COMMAND_KIND: &str = "test.chat.command";
const FENCE_KIND: &str = "test.fence.ping";
const HANG_GUARD: Duration = Duration::from_secs(30);

struct FakeDescriptor {
    id: &'static str,
    prefix: &'static str,
    family: Option<ChatTriggerFamily>,
}

impl TriggerCatalogEntry for FakeDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Chat
    }

    fn label(&self) -> &str {
        "fake"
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

impl TriggerKindDescriptor for FakeDescriptor {
    fn id(&self) -> &str {
        self.id
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::Universal
    }

    fn default_config(&self) -> TriggerConfig {
        TriggerConfig::new()
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Twitch),
            kind_prefix: Some(self.prefix.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn build_arg_stack(&self, _event: &Event) -> ArgStack {
        ArgStack::new()
    }

    fn chat_trigger_family(&self) -> Option<ChatTriggerFamily> {
        self.family
    }
}

fn trigger_registry() -> Arc<TriggerRegistry> {
    let mut registry = TriggerRegistry::new();
    for (id, prefix, family) in [
        (COMMAND_KIND, "test.chat", Some(ChatTriggerFamily::Command)),
        (FENCE_KIND, "test.fence", None),
    ] {
        registry
            .register(Box::new(FakeDescriptor { id, prefix, family }))
            .unwrap();
    }
    Arc::new(registry)
}

fn instance(kind_id: &str, rung: PermissionRung) -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: kind_id.to_owned(),
        name: "gated".to_owned(),
        overrides: BTreeMap::new(),
        enabled: true,
        user_defined: true,
        platform_scope: Default::default(),
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: rung,
    }
}

fn viewer_line() -> Event {
    let chat = ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: "m-1".to_owned(),
        author: "rando".to_owned(),
        author_color: None,
        segments: vec![ChatSegment::Text {
            text: "!go".to_owned(),
        }],
        badges: Vec::new(),
        is_event: false,
        event_detail: None,
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::Other,
        mirrored: false,
    };
    Event::new(
        EventSource::Twitch,
        "test.chat.message",
        json!({ (ChatPayload::KEY): serde_json::to_value(&chat).unwrap() }),
    )
}

struct Harness {
    bus: Arc<EventBus>,
    sub: EventSubscription,
    fence_action: ActionId,
    _evaluator: TriggerEvaluatorHandle,
    _backend: Sandboxed<Arc<SqliteBackend>>,
}

async fn harness_with_one_instance_on_two_actions(rung: PermissionRung) -> Harness {
    let backend = sandboxed_backend().await.map(Arc::new);
    let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;
    let queue = Queue {
        id: QueueId::new(),
        name: "serial".into(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::MIN,
    };
    dp.queue_repo().save(&queue).await.unwrap();

    let gated = instance(COMMAND_KIND, rung);
    let fence = instance(FENCE_KIND, PermissionRung::Everyone);
    let fence_action = ActionId::new();
    for (inst, action_id) in [
        (&gated, ActionId::new()),
        (&gated, ActionId::new()),
        (&fence, fence_action),
    ] {
        let action =
            forge_test_support::sequential_action(action_id, "gated", queue.id, Vec::new());
        dp.action_repo().save(&action).await.unwrap();
        dp.trigger_instance_repo().save(inst).await.unwrap();
        dp.trigger_instance_repo()
            .link_action(action_id, inst.id)
            .await
            .unwrap();
    }

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let sub = bus.subscribe();
    let catalog = Catalog::new(
        dp.action_repo(),
        dp.trigger_instance_repo(),
        dp.catalog_revision(),
    );
    let engine = spawn_action_engine(ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: Arc::clone(&catalog),
        actions: dp.action_repo(),
        history: dp.history_repo(),
        sub_action_registry: Arc::new(SubActionRegistry::new()),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: EngineTunables::default(),
    });
    let scheduler = QueueScheduler::spawn(engine, Arc::clone(&bus), vec![queue]);
    let evaluator = spawn_trigger_evaluator(
        Arc::clone(&bus),
        trigger_registry(),
        catalog,
        scheduler,
        EngineTunables::default(),
        |_: PlatformId| ChatEchoBounds::over_gateway(Duration::ZERO),
    );

    Harness {
        bus,
        sub,
        fence_action,
        _evaluator: evaluator,
        _backend: backend,
    }
}

impl Harness {
    async fn events_until_fence(&mut self, line: Event) -> Vec<Event> {
        self.bus.publish(line);
        self.bus.publish(Event::new(
            EventSource::Twitch,
            "test.fence.ping",
            json!({}),
        ));
        let fence_action = self.fence_action.to_string();
        let mut seen = Vec::new();
        tokio::time::timeout(HANG_GUARD, async {
            loop {
                match self.sub.recv().await {
                    Ok(event)
                        if event.kind == "action.done"
                            && event.payload["action_id"].as_str()
                                == Some(fence_action.as_str()) =>
                    {
                        return;
                    }
                    Ok(event) => seen.push(event),
                    Err(EventsError::LaggingReceiver) => {}
                    Err(e) => panic!("bus failed: {e:?}"),
                }
            }
        })
        .await
        .expect("the evaluator never reached the fence");
        seen
    }
}

fn count(seen: &[Event], kind: &str) -> usize {
    seen.iter().filter(|event| event.kind == kind).count()
}

mod refused_instance_on_two_actions {
    use super::*;

    #[tokio::test]
    async fn publishes_one_command_match() {
        let mut h = harness_with_one_instance_on_two_actions(PermissionRung::Moderator).await;

        let seen = h.events_until_fence(viewer_line()).await;

        assert_eq!(count(&seen, "command.matched"), 1);
    }

    #[tokio::test]
    async fn publishes_one_permission_refusal() {
        let mut h = harness_with_one_instance_on_two_actions(PermissionRung::Moderator).await;

        let seen = h.events_until_fence(viewer_line()).await;

        let reasons: Vec<_> = seen
            .iter()
            .filter(|event| event.kind == "trigger.blocked")
            .map(|event| event.payload["reason"].clone())
            .collect();
        assert_eq!(reasons, [json!("permission")]);
    }
}

mod admitted_instance_on_two_actions {
    use super::*;

    #[tokio::test]
    async fn publishes_one_command_match() {
        let mut h = harness_with_one_instance_on_two_actions(PermissionRung::Everyone).await;

        let seen = h.events_until_fence(viewer_line()).await;

        assert_eq!(count(&seen, "command.matched"), 1);
    }

    #[tokio::test]
    async fn runs_both_actions() {
        let mut h = harness_with_one_instance_on_two_actions(PermissionRung::Everyone).await;

        let seen = h.events_until_fence(viewer_line()).await;

        assert_eq!(count(&seen, "action.done"), 2);
    }
}
