use std::time::{Duration, Instant};

use super::healthy_receive_clock::HealthyReceiveClock;
use super::open_send::SendStage;

#[derive(Debug, Default)]
pub(super) struct BlanketGuard {
    outcome_deadline: Option<Instant>,
    settled_at_healthy: Option<Duration>,
}

impl BlanketGuard {
    pub(super) fn cold_start() -> Self {
        Self {
            outcome_deadline: None,
            settled_at_healthy: Some(Duration::ZERO),
        }
    }

    pub(super) fn absorb(&mut self, stage: SendStage, send_call_ceiling: Duration) {
        match stage {
            SendStage::Dispatched { at } => {
                let deadline = outcome_deadline(at, send_call_ceiling);
                self.outcome_deadline = Some(
                    self.outcome_deadline
                        .map_or(deadline, |held| held.max(deadline)),
                );
            }
            SendStage::AwaitingEcho { settled_at_healthy } => self.settle(settled_at_healthy),
        }
    }

    pub(super) fn advance(
        &mut self,
        at: Instant,
        clock: &HealthyReceiveClock,
        echo_bound: Duration,
    ) {
        if let Some(deadline) = self.outcome_deadline
            && deadline <= at
        {
            self.outcome_deadline = None;
            self.settle(clock.healthy_time_at(deadline));
        }
        if let Some(settled) = self.settled_at_healthy
            && clock.healthy_time_at(at).saturating_sub(settled) > echo_bound
        {
            self.settled_at_healthy = None;
        }
    }

    pub(super) fn is_active(&self) -> bool {
        self.outcome_deadline.is_some() || self.settled_at_healthy.is_some()
    }

    fn settle(&mut self, settled_at_healthy: Duration) {
        self.settled_at_healthy = Some(
            self.settled_at_healthy
                .map_or(settled_at_healthy, |held| held.max(settled_at_healthy)),
        );
    }
}

pub(super) fn outcome_deadline(dispatched_at: Instant, send_call_ceiling: Duration) -> Instant {
    dispatched_at
        .checked_add(send_call_ceiling)
        .unwrap_or(dispatched_at)
}
