use super::*;

#[derive(Default)]
pub(super) struct ReceiveHealthGauge {
    lines_flowing: bool,
}

impl ReceiveHealthGauge {
    pub(super) fn report(&mut self, lines_flowing: bool, bus: &dyn EventPublisher) {
        if self.lines_flowing == lines_flowing {
            return;
        }
        self.lines_flowing = lines_flowing;
        let health = if lines_flowing {
            ChatReceiveHealth::Healthy
        } else {
            ChatReceiveHealth::Unhealthy
        };
        ChatReceiveHealthChanged { health }.publish(bus, EventSource::Twitch, None);
    }
}

pub(super) async fn await_tracker_change(revisions: &mut CollectionRevisions) {
    match revisions.changed().await {
        RevisionWait::Changed => {}
        RevisionWait::SignalDropped => std::future::pending().await,
    }
}

impl ChatSession {
    pub(super) fn assess_receive(&mut self, socket_live: bool, subscriptions_settled: bool) {
        let lines_flowing = socket_live
            && subscriptions_settled
            && self.config.tracker.is_active(topics::CHANNEL_CHAT_MESSAGE);
        self.receive_health
            .report(lines_flowing, self.config.bus.as_ref());
    }

    pub(super) fn lose_receive(&mut self) {
        self.receive_health.report(false, self.config.bus.as_ref());
    }
}
