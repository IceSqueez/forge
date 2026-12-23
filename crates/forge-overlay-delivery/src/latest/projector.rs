use std::sync::Arc;

use forge_net::TaskOwner;

use crate::latest::LatestValues;
use forge_bus::EventBus;

pub const LATEST_VALUES: &str = "latest_values";

pub fn spawn_latest_projector(bus: &Arc<EventBus>, values: LatestValues, tasks: &TaskOwner) {
    let mut subscription = bus.subscribe_critical(LATEST_VALUES);
    let stop = tasks.clone();
    tasks.spawn(async move {
        loop {
            tokio::select! {
                biased;
                () = stop.stopped() => break,
                received = subscription.recv() => match received {
                    Some(event) => values.project(&event).await,
                    None => return,
                },
            }
        }
        while let Some(event) = subscription.try_recv() {
            values.project(&event).await;
        }
    });
}
