use std::sync::Arc;
use std::time::SystemTime;

use time::OffsetDateTime;
use tokio::sync::watch;

use crate::api::quota_state::{QUOTA_RESET_WAKE_MARGIN, until_next_reset};

#[derive(Clone)]
pub(crate) struct QuotaLatch {
    exhausted_until: Arc<watch::Sender<Option<SystemTime>>>,
}

impl Default for QuotaLatch {
    fn default() -> Self {
        Self {
            exhausted_until: Arc::new(watch::Sender::new(None)),
        }
    }
}

impl QuotaLatch {
    pub(crate) fn latch(&self, now: OffsetDateTime) {
        let reset_at = SystemTime::from(now) + until_next_reset(now);
        self.exhausted_until.send_if_modified(|until| match until {
            Some(current) if *current >= reset_at => false,
            _ => {
                *until = Some(reset_at);
                true
            }
        });
    }

    pub(crate) fn exhausted_until(&self) -> Option<SystemTime> {
        *self.exhausted_until.borrow()
    }

    pub(crate) fn holds_at(&self, now: OffsetDateTime) -> bool {
        match self.exhausted_until() {
            Some(reset_at) if SystemTime::from(now) < reset_at => true,
            Some(reset_at) => {
                self.release(reset_at);
                false
            }
            None => false,
        }
    }

    pub(crate) async fn release_at_reset(&self) {
        let Some(reset_at) = self.exhausted_until() else {
            return;
        };
        let remaining = reset_at
            .duration_since(SystemTime::now())
            .unwrap_or_default();
        tokio::time::sleep(remaining + QUOTA_RESET_WAKE_MARGIN).await;
        self.release(reset_at);
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<Option<SystemTime>> {
        self.exhausted_until.subscribe()
    }

    fn release(&self, reset_at: SystemTime) {
        self.exhausted_until.send_if_modified(|until| {
            if *until == Some(reset_at) {
                *until = None;
                true
            } else {
                false
            }
        });
    }
}
