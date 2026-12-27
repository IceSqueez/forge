#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use crate::common;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::EngineTunables;
use forge_events::EventSubscription;
use forge_events::{Event, EventSource, EventsError};
use forge_platform_core::ChatEchoBounds;
use forge_registry::{
    ChatTriggerFamily, EventFilter, KindPlatformContract, TriggerCatalogEntry, TriggerCategory,
    TriggerKindDescriptor, TriggerRegistry,
};
use forge_runtime::{FrozenRuntime, RuntimeWiring};
use forge_storage::DataProvider;
use forge_types::{
    Action, ActionId, ArgStack, AuthorAccount, ChatPayload, ChatSegment, ModerationMarks,
    PermissionRung, Queue, QueueId, TriggerConfig, TriggerInstance, TriggerInstanceId, UserBadge,
    Variant,
};
use serde_json::json;
use tempfile::TempDir;

const CHAT_COMMAND_KIND: &str = "test.chat.command";
const PLAIN_KIND: &str = "test.plain.ping";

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
        let mut cfg = TriggerConfig::new();
        cfg.insert("phrase".to_owned(), Variant::String("!go".to_owned()));
        cfg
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
    fn build_arg_stack(&self, event: &Event) -> ArgStack {
        let user = event
            .payload
            .get("user")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        ArgStack::new().set("user".to_owned(), Variant::String(user))
    }
    fn chat_trigger_family(&self) -> Option<ChatTriggerFamily> {
        self.family
    }
}

fn register_fake_triggers(registry: &mut TriggerRegistry) {
    registry
        .register(Box::new(FakeDescriptor {
            id: CHAT_COMMAND_KIND,
            prefix: "test.chat",
            family: Some(ChatTriggerFamily::Command),
        }))
        .unwrap();
    registry
        .register(Box::new(FakeDescriptor {
            id: PLAIN_KIND,
            prefix: "test.plain",
            family: None,
        }))
        .unwrap();
}

fn instance(kind_id: &str, rung: PermissionRung, cooldown_secs: u32) -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: kind_id.to_owned(),
        name: "gated".to_owned(),
        overrides: BTreeMap::new(),
        enabled: true,
        user_defined: true,
        platform_scope: Default::default(),
        cooldown_secs,
        cooldown_global: true,
        permission_rung: rung,
    }
}

fn log_action(id: ActionId, queue_id: QueueId) -> Action {
    forge_test_support::sequential_action(
        id,
        "gated-action",
        queue_id,
        vec![common::log_write_step("fired")],
    )
}

fn chat_event(user: &str, badges: Vec<UserBadge>) -> Event {
    line_from(user, AuthorAccount::Other, badges)
}

fn line_from(user: &str, account: AuthorAccount, badges: Vec<UserBadge>) -> Event {
    let chat = ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: "m-1".to_owned(),
        author: user.to_owned(),
        author_color: None,
        segments: vec![ChatSegment::Text {
            text: "!go".to_owned(),
        }],
        badges,
        is_event: false,
        event_detail: None,
        moderation: ModerationMarks::default(),
        author_account: account,
        mirrored: false,
    };
    Event::new(
        EventSource::Twitch,
        "test.chat.message",
        json!({
            "user": user,
            (ChatPayload::KEY): serde_json::to_value(&chat).unwrap(),
        }),
    )
}

fn plain_event(user: &str) -> Event {
    Event::new(
        EventSource::Twitch,
        "test.plain.ping",
        json!({ "user": user }),
    )
}

struct Harness {
    bus: Arc<EventBus>,
    sub: EventSubscription,
    _runtime: FrozenRuntime,
    _media: TempDir,
}

async fn harness(instances: &[(&TriggerInstance, ActionId)]) -> Harness {
    harness_tuned(instances, EngineTunables::default()).await
}

async fn harness_tuned(
    instances: &[(&TriggerInstance, ActionId)],
    tunables: EngineTunables,
) -> Harness {
    let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
        .await
        .into_parts();
    let backend = Arc::new(backend);
    let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;

    let queue_id = QueueId::new();
    let queue = Queue {
        id: queue_id,
        name: "gate".into(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::new(8).unwrap(),
    };
    dp.queue_repo().save(&queue).await.unwrap();

    let mut saved_actions = Vec::new();
    for &(inst, action_id) in instances {
        if !saved_actions.contains(&action_id) {
            dp.action_repo()
                .save(&log_action(action_id, queue_id))
                .await
                .unwrap();
            saved_actions.push(action_id);
        }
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
    let mut parts = common::wiring_parts(dp, Arc::clone(&bus)).await;
    parts.config = tunables;
    parts.chat_echo_bounds = |_| ChatEchoBounds::over_gateway(Duration::ZERO);
    let mut wiring = RuntimeWiring::new(parts);
    wiring.register_core_sub_actions().unwrap();
    register_fake_triggers(wiring.triggers_mut());
    let runtime = wiring.freeze().await;

    Harness {
        bus,
        sub,
        _runtime: runtime,
        _media: media,
    }
}

const HANG_GUARD: Duration = Duration::from_secs(30);

async fn next_kind(sub: &mut EventSubscription, target: &str) -> Option<Event> {
    tokio::time::timeout(HANG_GUARD, async {
        loop {
            match sub.recv().await {
                Ok(ev) if ev.kind == target => return Some(ev),
                Ok(_) | Err(EventsError::LaggingReceiver) => {}
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
}

async fn next_outcome(sub: &mut EventSubscription) -> Event {
    tokio::time::timeout(HANG_GUARD, async {
        loop {
            match sub.recv().await {
                Ok(ev) if ev.kind == "action.done" || ev.kind == "trigger.blocked" => return ev,
                Ok(_) | Err(EventsError::LaggingReceiver) => {}
                Err(e) => panic!("bus failed: {e:?}"),
            }
        }
    })
    .await
    .expect("the invocation never reached an outcome")
}

fn block_reason(event: &Event) -> &str {
    event.payload["reason"].as_str().unwrap_or("")
}

#[tokio::test]
async fn non_chat_trigger_kind_stays_cooldown_gated() {
    let inst = instance(PLAIN_KIND, PermissionRung::Everyone, 30);
    let mut h = harness(&[(&inst, ActionId::new())]).await;

    h.bus.publish(plain_event("rando"));
    assert!(next_kind(&mut h.sub, "action.done").await.is_some());

    h.bus.publish(plain_event("rando"));
    let blocked = next_kind(&mut h.sub, "trigger.blocked")
        .await
        .expect("the second invocation inside the window must be throttled");
    assert_eq!(block_reason(&blocked), "cooldown");
}

#[tokio::test]
async fn runtime_cooldown_capacity_reaches_trigger_evaluator() {
    let plain = instance(PLAIN_KIND, PermissionRung::Everyone, 30);
    let chat = instance(CHAT_COMMAND_KIND, PermissionRung::Everyone, 30);
    let tunables = EngineTunables {
        max_cooldown_entries: 1,
        ..EngineTunables::default()
    };
    let mut h = harness_tuned(
        &[(&plain, ActionId::new()), (&chat, ActionId::new())],
        tunables,
    )
    .await;

    h.bus.publish(plain_event("rando"));
    assert_eq!(next_outcome(&mut h.sub).await.kind, "action.done");
    h.bus.publish(chat_event("rando", Vec::new()));
    assert_eq!(next_outcome(&mut h.sub).await.kind, "action.done");

    h.bus.publish(plain_event("rando"));
    assert_eq!(
        next_outcome(&mut h.sub).await.kind,
        "action.done",
        "a one-entry cooldown map evicts the first window when the second is stamped"
    );
}
