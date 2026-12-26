use std::sync::Mutex;

use forge_events::{ChatReceiveHealth, ChatReceiveHealthChanged, Event, EventSource, TypedEvent};
use forge_types::RecoverMutex;
use tokio::sync::mpsc::UnboundedSender;

pub(super) struct ReceiveHealthSignal {
    lane: UnboundedSender<Event>,
    reported: Mutex<ChatReceiveHealth>,
}

impl ReceiveHealthSignal {
    pub(super) fn new(lane: UnboundedSender<Event>) -> Self {
        Self {
            lane,
            reported: Mutex::new(ChatReceiveHealth::Unhealthy),
        }
    }

    pub(super) fn report(&self, health: ChatReceiveHealth) {
        let mut reported = self.reported.lock_recover();
        if *reported == health {
            return;
        }
        *reported = health;
        let fact = ChatReceiveHealthChanged { health }.into_event(EventSource::YouTube, None);
        if self.lane.send(fact).is_err() {
            tracing::debug!("youtube chat receive health not forwarded: event lane closed");
        }
    }
}
