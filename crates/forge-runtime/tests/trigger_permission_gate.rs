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
use forge_events::{
    ChatReceiveHealth, ChatReceiveHealthChanged, Event, EventSource, EventsError, TypedEvent,
};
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
const FENCE_KIND: &str = "test.fence.ping";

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
    registry
        .register(Box::new(FakeDescriptor {
            id: FENCE_KIND,
            prefix: "test.fence",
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

fn streamer_line() -> Event {
    line_from(
        "owner",
        AuthorAccount::Streamer,
        vec![UserBadge::Broadcaster],
    )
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
    fence_action: ActionId,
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

    let fence = instance(FENCE_KIND, PermissionRung::Everyone, 0);
    let fence_action = ActionId::new();
    let mut saved_actions = Vec::new();
    let fenced = instances.iter().copied().chain([(&fence, fence_action)]);
    for (inst, action_id) in fenced {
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
        fence_action,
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

fn count(seen: &[Event], kind: &str) -> usize {
    seen.iter().filter(|e| e.kind == kind).count()
}

async fn drain_kinds(
    h: &mut Harness,
    targets: &[&str],
    settled: impl Fn(&[Event]) -> bool,
) -> Vec<Event> {
    let fence_action = h.fence_action.to_string();
    let mut seen = Vec::new();
    let mut fence_published = false;
    tokio::time::timeout(HANG_GUARD, async {
        loop {
            if !fence_published && settled(&seen) {
                h.bus.publish(Event::new(
                    EventSource::Twitch,
                    FENCE_KIND,
                    json!({ "user": "fence" }),
                ));
                fence_published = true;
            }
            match h.sub.recv().await {
                Ok(ev)
                    if ev.kind == "action.done"
                        && ev.payload["action_id"].as_str() == Some(fence_action.as_str()) =>
                {
                    return;
                }
                Ok(ev) if targets.contains(&ev.kind.as_str()) => seen.push(ev),
                Ok(_) | Err(EventsError::LaggingReceiver) => {}
                Err(e) => panic!("bus failed: {e:?}"),
            }
        }
    })
    .await
    .expect("the evaluator never reached the fence");
    seen
}

async fn outlive_cold_start_guard(h: &mut Harness) {
    h.bus.publish(
        ChatReceiveHealthChanged {
            health: ChatReceiveHealth::Healthy,
        }
        .into_event(EventSource::Twitch, None),
    );
    drain_kinds(h, &[], |_| true).await;
}

fn block_reason(event: &Event) -> &str {
    event.payload["reason"].as_str().unwrap_or("")
}

#[tokio::test]
async fn unauthorized_invocation_never_consumes_cooldown_window() {
    let inst = instance(CHAT_COMMAND_KIND, PermissionRung::Moderator, 30);
    let action_id = ActionId::new();
    let mut h = harness(&[(&inst, action_id)]).await;

    for _ in 0..2 {
        h.bus.publish(chat_event("rando", vec![]));
        let blocked = next_kind(&mut h.sub, "trigger.blocked")
            .await
            .expect("an unauthorized invocation must be recorded as blocked");
        assert_eq!(block_reason(&blocked), "permission");
    }

    h.bus
        .publish(chat_event("mod_user", vec![UserBadge::Moderator]));
    assert!(
        next_kind(&mut h.sub, "action.done").await.is_some(),
        "the permission gate runs first, so denied spam must leave the cooldown window unstamped"
    );
}

#[tokio::test]
async fn two_instances_matching_one_message_each_emit_their_own_command_matched() {
    let first = instance(CHAT_COMMAND_KIND, PermissionRung::Everyone, 0);
    let second = instance(CHAT_COMMAND_KIND, PermissionRung::Everyone, 0);
    let mut h = harness(&[(&first, ActionId::new()), (&second, ActionId::new())]).await;

    h.bus.publish(chat_event("rando", vec![]));
    let matched = drain_kinds(&mut h, &["command.matched"], |s| s.len() >= 2).await;
    assert_eq!(
        matched.len(),
        2,
        "the per-event emission latch is retired: every matching instance reports for itself"
    );
}

#[tokio::test]
async fn one_instance_on_two_actions_records_a_single_refusal_per_message() {
    let inst = instance(CHAT_COMMAND_KIND, PermissionRung::Moderator, 0);
    let mut h = harness(&[(&inst, ActionId::new()), (&inst, ActionId::new())]).await;

    h.bus.publish(chat_event("rando", vec![]));
    let seen = drain_kinds(&mut h, &["command.matched", "trigger.blocked"], |s| {
        count(s, "command.matched") >= 1 && count(s, "trigger.blocked") >= 1
    })
    .await;

    let matched = seen.iter().filter(|e| e.kind == "command.matched").count();
    let blocked: Vec<_> = seen
        .iter()
        .filter(|e| e.kind == "trigger.blocked")
        .collect();

    assert_eq!(
        matched, 1,
        "the decision is per instance, so fanning the instance across actions must not multiply the match record"
    );
    assert_eq!(
        blocked.len(),
        1,
        "one refused chatter on one message is one refusal, however many actions the instance drives"
    );
    assert_eq!(block_reason(blocked[0]), "permission");
}

#[tokio::test]
async fn one_authorized_instance_on_two_actions_matches_once_and_dispatches_twice() {
    let inst = instance(CHAT_COMMAND_KIND, PermissionRung::Everyone, 0);
    let mut h = harness(&[(&inst, ActionId::new()), (&inst, ActionId::new())]).await;

    h.bus.publish(chat_event("rando", vec![]));
    let seen = drain_kinds(&mut h, &["command.matched", "action.done"], |s| {
        count(s, "command.matched") >= 1 && count(s, "action.done") >= 2
    })
    .await;

    assert_eq!(
        seen.iter().filter(|e| e.kind == "command.matched").count(),
        1,
        "collapsing the duplicate decision must not depend on the gate outcome"
    );
    assert_eq!(
        seen.iter().filter(|e| e.kind == "action.done").count(),
        2,
        "every linked action still runs: deduplication covers the decision, not the dispatch"
    );
}

#[tokio::test]
async fn two_instances_matching_one_message_get_independent_gate_outcomes() {
    let open = instance(CHAT_COMMAND_KIND, PermissionRung::Everyone, 0);
    let gated = instance(CHAT_COMMAND_KIND, PermissionRung::Moderator, 0);
    let gated_id = gated.id;
    let mut h = harness(&[(&open, ActionId::new()), (&gated, ActionId::new())]).await;

    h.bus.publish(chat_event("rando", vec![]));
    let seen = drain_kinds(&mut h, &["trigger.blocked", "action.done"], |s| {
        count(s, "trigger.blocked") >= 1 && count(s, "action.done") >= 1
    })
    .await;

    let blocked: Vec<_> = seen
        .iter()
        .filter(|e| e.kind == "trigger.blocked")
        .collect();
    assert_eq!(blocked.len(), 1, "only the gated instance may be refused");
    assert_eq!(
        blocked[0].payload["instance_id"],
        json!(gated_id),
        "the refusal must be attributed to the instance that produced it"
    );
    assert!(
        seen.iter().any(|e| e.kind == "action.done"),
        "the open instance must still dispatch on the same message"
    );
}

#[tokio::test]
async fn a_missing_or_malformed_chat_envelope_resolves_to_the_floor_rung() {
    let inst = instance(CHAT_COMMAND_KIND, PermissionRung::Subscriber, 0);
    let mut h = harness(&[(&inst, ActionId::new())]).await;

    for payload in [
        json!({ "user": "rando" }),
        json!({ "user": "rando", (ChatPayload::KEY): 42 }),
        json!({ "user": "rando", (ChatPayload::KEY): { "badges": ["moderator"] } }),
    ] {
        let event = Event::new(EventSource::Twitch, "test.chat.message", payload.clone());
        let cause = event.id;
        h.bus.publish(event);

        let blocked = next_kind(&mut h.sub, "trigger.blocked")
            .await
            .unwrap_or_else(|| panic!("an unusable role signal must gate: {payload}"));
        assert_eq!(block_reason(&blocked), "permission");
        assert_eq!(blocked.payload["rung_resolved"], json!("everyone"));
        assert_eq!(blocked.payload["rung_required"], json!("subscriber"));
        assert_eq!(blocked.caused_by, Some(cause));
    }
}

#[tokio::test]
async fn a_non_chat_trigger_kind_ignores_the_permission_rung() {
    let inst = instance(PLAIN_KIND, PermissionRung::Broadcaster, 0);
    let mut h = harness(&[(&inst, ActionId::new())]).await;

    h.bus.publish(plain_event("rando"));
    assert!(
        next_kind(&mut h.sub, "action.done").await.is_some(),
        "a kind with no chatter role signal must not be permission-gated"
    );
}

#[tokio::test]
async fn a_non_chat_trigger_kind_is_still_cooldown_gated() {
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
async fn broadcaster_passes_permission_but_stays_cooldown_gated() {
    let inst = instance(CHAT_COMMAND_KIND, PermissionRung::Broadcaster, 30);
    let mut h = harness(&[(&inst, ActionId::new())]).await;
    outlive_cold_start_guard(&mut h).await;

    h.bus.publish(streamer_line());
    assert!(
        next_kind(&mut h.sub, "action.done").await.is_some(),
        "the top rung passes the permission gate by definition"
    );

    let second = streamer_line();
    let cause = second.id;
    h.bus.publish(second);
    let blocked = next_kind(&mut h.sub, "trigger.blocked")
        .await
        .expect("forge ships no broadcaster cooldown exemption");
    assert_eq!(block_reason(&blocked), "cooldown");
    assert!(
        blocked.payload["remaining_ms"]
            .as_u64()
            .is_some_and(|ms| ms > 0),
        "a cooldown refusal must report the remaining window"
    );
    assert!(
        blocked.payload.get("rung_required").is_none()
            && blocked.payload.get("rung_resolved").is_none(),
        "a cooldown refusal makes no rung assertion"
    );
    assert_eq!(blocked.caused_by, Some(cause));
}

#[tokio::test]
async fn the_runtime_cooldown_capacity_reaches_the_trigger_evaluator() {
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
