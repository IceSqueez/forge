use std::time::{Duration, Instant};

use forge_events::ChatReceiveHealth;

#[derive(Debug, Default)]
pub(super) struct HealthyReceiveClock {
    accumulated: Duration,
    healthy_since: Option<Instant>,
    latest: Option<Instant>,
}

impl HealthyReceiveClock {
    pub(super) fn reach(&mut self, at: Instant) -> Instant {
        let reached = self.latest.map_or(at, |latest| latest.max(at));
        self.latest = Some(reached);
        reached
    }

    pub(super) fn healthy_time_at(&self, at: Instant) -> Duration {
        let running = self
            .healthy_since
            .map(|since| at.saturating_duration_since(since))
            .unwrap_or_default();
        self.accumulated.saturating_add(running)
    }

    pub(super) fn set_health(&mut self, health: ChatReceiveHealth, at: Instant) {
        match (health, self.healthy_since) {
            (ChatReceiveHealth::Healthy, None) => self.healthy_since = Some(at),
            (ChatReceiveHealth::Unhealthy, Some(since)) => {
                self.accumulated = self
                    .accumulated
                    .saturating_add(at.saturating_duration_since(since));
                self.healthy_since = None;
            }
            (ChatReceiveHealth::Healthy, Some(_)) | (ChatReceiveHealth::Unhealthy, None) => {}
        }
    }
}
