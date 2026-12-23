use std::sync::Arc;

use forge_events::Event;
use forge_storage::{ViewerMessage, ViewerRepo};
use forge_types::ChatViewer;

use forge_bus::EventBus;
use forge_bus::{BATCH_WRITE_TIMEOUT, BatchSink, MappedEvents, run_batched};
use forge_bus::{ConsumerLossCounters, DeliveryTier};

pub const VIEWER_TRACKER: &str = "viewer_tracker";

pub fn spawn_viewer_tracker(bus: Arc<EventBus>, repo: Arc<dyn ViewerRepo>) {
    let intake = MappedEvents::new(bus.subscribe_critical(VIEWER_TRACKER), viewer_message);
    let sink = ViewerSink {
        repo,
        loss: bus.loss_counters(VIEWER_TRACKER, DeliveryTier::Critical),
    };
    tokio::spawn(run_batched(
        intake,
        sink,
        bus.batch_policy(),
        bus.flush_ticket(),
    ));
}

struct ViewerSink {
    repo: Arc<dyn ViewerRepo>,
    loss: Arc<ConsumerLossCounters>,
}

impl BatchSink for ViewerSink {
    type Item = ViewerMessage;

    async fn flush(&mut self, batch: &mut Vec<ViewerMessage>) {
        let rows = batch.len() as u64;
        match tokio::time::timeout(BATCH_WRITE_TIMEOUT, self.repo.record_messages(batch)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                tracing::warn!(error = %e, rows, "viewer tracker batch failed; messages not counted");
                self.loss.unwritten(rows);
            }
            Err(_) => {
                tracing::warn!(rows, "viewer tracker batch timed out; messages not counted");
                self.loss.unwritten(rows);
            }
        }
        batch.clear();
    }

    fn abandon(&mut self, rows: u64) -> u64 {
        self.loss.unwritten(rows);
        rows
    }
}

fn viewer_message(event: &Event) -> Option<ViewerMessage> {
    if event.replay {
        return None;
    }
    let platform = event.source.to_platform_id()?;
    let viewer = ChatViewer::read(&event.payload)?;
    Some(ViewerMessage {
        platform,
        viewer_id: viewer.id,
        username: viewer.name,
    })
}
