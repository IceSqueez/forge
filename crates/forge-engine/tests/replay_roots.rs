#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test fixtures assert directly"
)]

use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{QueueAdmission, QueueScheduler, SchedulerRequest, spawn_action_engine};
use forge_events::EventSubscription;
use forge_events::{Event, EventSource, EventsError};
use forge_registry::SubActionRegistry;
use forge_storage::DataProvider;
use forge_types::{ActionId, ArgStack, SubActionStep};
use tempfile::TempDir;

const PIPELINE_TIMEOUT_MS: u64 = 30_000;

async fn make_dp() -> (Arc<dyn DataProvider>, TempDir) {
    let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
        .await
        .into_parts();
    (Arc::new(backend), media)
}

async fn collect_until_kind(
    sub: &mut EventSubscription,
    target: &str,
    timeout_ms: u64,
) -> Vec<Event> {
    let mut collected = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, sub.recv()).await {
            Ok(Ok(ev)) => {
                let is_target = ev.kind == target;
                collected.push(ev);
                if is_target {
                    break;
                }
            }
            Ok(Err(EventsError::LaggingReceiver)) => {}
            Ok(Err(_)) | Err(_) => break,
        }
    }
    collected
}

async fn recv_next_event(sub: &mut EventSubscription, timeout_ms: u64) -> Option<Event> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return None;
        }
        match tokio::time::timeout(remaining, sub.recv()).await {
            Ok(Ok(ev)) => return Some(ev),
            Ok(Err(EventsError::LaggingReceiver)) => {}
            Ok(Err(_)) | Err(_) => return None,
        }
    }
}

struct PipelineFixture {
    bus: Arc<EventBus>,
    _media: TempDir,
}

async fn spawn_pipeline() -> PipelineFixture {
    let (dp, media) = make_dp().await;

    let queue = dp
        .queue_repo()
        .get_by_name("Default")
        .await
        .unwrap()
        .expect("Default queue must be seeded by migration 0002_action_engine.sql");

    let queue_id = queue.id;
    let action_id = ActionId::new();
    let action = forge_test_support::sequential_action(
        action_id,
        "replay-test action",
        queue_id,
        vec![SubActionStep {
            kind_id: "core.log.write".to_owned(),
            config: {
                let mut c = std::collections::BTreeMap::new();
                c.insert(
                    "message".to_owned(),
                    forge_types::Variant::String("replay test step".to_owned()),
                );
                c
            },
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }],
    );
    dp.action_repo().save(&action).await.unwrap();

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: forge_engine::Catalog::new(
            dp.action_repo(),
            dp.trigger_instance_repo(),
            dp.catalog_revision(),
        ),
        actions: dp.action_repo(),
        history: dp.history_repo(),
        sub_action_registry: Arc::new(SubActionRegistry::new()),
        cancel_registry: Arc::new(forge_engine::ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    let scheduler = QueueScheduler::spawn(engine, Arc::clone(&bus), vec![queue]);

    let mut listener_sub = bus.subscribe();
    let sched_clone = scheduler.clone();
    tokio::spawn(async move {
        while let Ok(event) = listener_sub.recv().await {
            if event.source == EventSource::Twitch && event.kind == "chat.message" {
                let req = SchedulerRequest {
                    queue_id,
                    action_id,
                    trigger_event_id: event.id,
                    trigger_kind: None,
                    manual_test: false,
                    initial_args: ArgStack::new(),
                    admission: QueueAdmission::default(),
                };
                sched_clone
                    .dispatch(req)
                    .expect("dispatch of the replayed chat event");
            }
        }
    });

    PipelineFixture { bus, _media: media }
}

fn make_chat_event(msg: &str) -> Event {
    Event::new(
        EventSource::Twitch,
        "chat.message",
        serde_json::json!({
            "message": msg,
            "user_login": "tester_ua",
        }),
    )
}

async fn run_to_done(sub: &mut EventSubscription) -> Vec<Event> {
    let run = collect_until_kind(sub, "action.done", PIPELINE_TIMEOUT_MS).await;
    assert!(
        run.iter().any(|e| e.kind == "action.done"),
        "run must reach action.done within timeout"
    );
    run
}

mod replay {
    use super::*;

    #[tokio::test]
    async fn downstream_run_reuses_no_original_ids() {
        let fixture = spawn_pipeline().await;
        let bus = &fixture.bus;
        let mut sub = bus.subscribe();
        let original_chat = make_chat_event("trigger arg1");
        let original_chat_id = original_chat.id;
        bus.publish(original_chat);
        let original_ids: std::collections::HashSet<_> =
            run_to_done(&mut sub).await.iter().map(|e| e.id).collect();

        bus.replay_and_publish(original_chat_id).await.unwrap();
        recv_next_event(&mut sub, 500)
            .await
            .expect("replayed root event must arrive");
        let replay_run = run_to_done(&mut sub).await;

        let reused: Vec<_> = replay_run
            .iter()
            .filter(|ev| original_ids.contains(&ev.id))
            .map(|ev| ev.kind.clone())
            .collect();
        assert!(reused.is_empty(), "replay reused ids of {reused:?}");
    }

    #[tokio::test]
    async fn causation_chain_roots_at_replayed_event() {
        let fixture = spawn_pipeline().await;
        let bus = &fixture.bus;
        let mut sub = bus.subscribe();
        let original_chat = make_chat_event("trigger chain");
        let original_chat_id = original_chat.id;
        bus.publish(original_chat);
        run_to_done(&mut sub).await;

        bus.replay_and_publish(original_chat_id).await.unwrap();
        let replayed_root_id = recv_next_event(&mut sub, 500)
            .await
            .expect("replayed root event must arrive")
            .id;
        let replay_run = run_to_done(&mut sub).await;

        let cause_of = |kind: &str| {
            replay_run
                .iter()
                .find(|e| e.kind == kind)
                .map(|e| (e.id, e.caused_by))
                .unwrap_or_else(|| panic!("{kind} must appear in replay run"))
        };
        let (start_id, start_cause) = cause_of("action.start");
        assert_eq!(
            (
                start_cause,
                cause_of("subaction.run").1,
                cause_of("action.done").1
            ),
            (Some(replayed_root_id), Some(start_id), Some(start_id))
        );
    }
}
