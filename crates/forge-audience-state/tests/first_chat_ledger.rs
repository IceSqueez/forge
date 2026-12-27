#![expect(clippy::unwrap_used, reason = "test fixtures")]

use std::sync::Arc;
use std::time::Duration;

use forge_audience_state::{FirstChatLedger, spawn_viewer_tracker};
use forge_bus::{EventBus, EventStamp, NullEventLogRepo};
use forge_events::{Event, EventSource};
use forge_storage::MockViewerRepo;
use forge_storage::{DataProvider, ViewerRepo};
use forge_types::ChatViewer;
use tokio::time::timeout;

const RECV_TIMEOUT: Duration = Duration::from_secs(30);
const CONCURRENT_PUBLISHERS: usize = 32;

fn chat_line(viewer_id: &str) -> Event {
    let mut payload = serde_json::json!({ "message": "hi" });
    ChatViewer::new(viewer_id, viewer_id).attach(&mut payload);
    Event::new(EventSource::Twitch, "twitch.channel.chat.message", payload)
}

fn bus_with(ledger: Option<FirstChatLedger>) -> Arc<EventBus> {
    let stamps = ledger
        .into_iter()
        .map(|ledger| Box::new(ledger) as Box<dyn EventStamp>)
        .collect();
    EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig {
            stamps,
            ..forge_bus::EventBusConfig::default()
        },
    )
}

async fn empty_history_ledger() -> FirstChatLedger {
    let mut repo = MockViewerRepo::new();
    repo.expect_list().return_once(|| Ok(Vec::new()));
    FirstChatLedger::load(&repo).await.unwrap()
}

async fn published_flags(bus: &EventBus, viewer_ids: &[&str]) -> Vec<bool> {
    let mut sub = bus.subscribe();
    for viewer_id in viewer_ids {
        bus.publish(chat_line(viewer_id));
    }
    let mut flags = Vec::with_capacity(viewer_ids.len());
    for _ in viewer_ids {
        let event = timeout(RECV_TIMEOUT, sub.recv()).await.unwrap().unwrap();
        flags.push(ChatViewer::read(&event.payload).unwrap().first_message);
    }
    flags
}

mod publish_stamp {
    use super::*;

    #[tokio::test]
    async fn reaches_subscriber() {
        let bus = bus_with(Some(empty_history_ledger().await));
        let mut sub = bus.subscribe();

        bus.publish(chat_line("alice"));

        let delivered = timeout(RECV_TIMEOUT, sub.recv()).await.unwrap().unwrap();
        assert!(ChatViewer::read(&delivered.payload).unwrap().first_message);
    }

    #[tokio::test]
    async fn is_kept_in_recent_ring() {
        let bus = bus_with(Some(empty_history_ledger().await));
        let line = chat_line("alice");
        let id = line.id;

        bus.publish(line);

        let kept = bus.lookup(id).unwrap();
        assert!(ChatViewer::read(&kept.payload).unwrap().first_message);
    }
}

#[tokio::test]
async fn bus_without_ledger_flags_nobody_first() {
    let bus = bus_with(None);

    assert_eq!(
        published_flags(&bus, &["alice", "alice"]).await,
        [false, false]
    );
}

mod ledger {
    use super::*;

    #[tokio::test]
    async fn concurrent_lines_of_one_viewer_yield_one_first() {
        let bus = bus_with(Some(empty_history_ledger().await));
        let mut sub = bus.subscribe();
        let barrier = std::sync::Barrier::new(CONCURRENT_PUBLISHERS);
        std::thread::scope(|scope| {
            for _ in 0..CONCURRENT_PUBLISHERS {
                scope.spawn(|| {
                    barrier.wait();
                    bus.publish(chat_line("alice"));
                });
            }
        });

        let mut firsts = 0;
        for _ in 0..CONCURRENT_PUBLISHERS {
            let event = timeout(RECV_TIMEOUT, sub.recv()).await.unwrap().unwrap();
            if ChatViewer::read(&event.payload).unwrap().first_message {
                firsts += 1;
            }
        }
        assert_eq!(firsts, 1);
    }

    #[tokio::test]
    async fn greeted_viewer_is_not_first_after_restart() {
        let (backend, _media) = forge_storage_sqlite::test_support::sandboxed_backend()
            .await
            .into_parts();
        let viewers: Arc<dyn ViewerRepo> = backend.viewer_repo();

        let before = bus_with(Some(FirstChatLedger::load(viewers.as_ref()).await.unwrap()));
        spawn_viewer_tracker(Arc::clone(&before), Arc::clone(&viewers));
        assert_eq!(published_flags(&before, &["alice"]).await, [true]);
        before.shutdown();
        before.await_flush().await;

        let after = bus_with(Some(FirstChatLedger::load(viewers.as_ref()).await.unwrap()));
        assert_eq!(
            published_flags(&after, &["alice", "bob"]).await,
            [false, true]
        );
    }
}
