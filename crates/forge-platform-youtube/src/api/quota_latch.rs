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
        let mut until_rx = self.subscribe();
        let remaining = reset_at
            .duration_since(SystemTime::now())
            .unwrap_or_default();
        tokio::select! {
            () = tokio::time::sleep(remaining + QUOTA_RESET_WAKE_MARGIN) => self.release(reset_at),
            _ = until_rx.wait_for(Option::is_none) => {}
        }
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

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use time::OffsetDateTime;

    use super::QuotaLatch;

    const PACIFIC_FORENOON: OffsetDateTime = at(1_796_299_200);
    const NEXT_PACIFIC_MIDNIGHT: OffsetDateTime = at(1_796_371_200);
    const NANO: Duration = Duration::from_nanos(1);

    const fn at(unix: i64) -> OffsetDateTime {
        match OffsetDateTime::from_unix_timestamp(unix) {
            Ok(instant) => instant,
            Err(_) => panic!("invalid fixture instant"),
        }
    }

    fn latched_at(now: OffsetDateTime) -> QuotaLatch {
        let latch = QuotaLatch::default();
        latch.latch(now);
        latch
    }

    mod latch {
        use super::*;

        #[test]
        fn holds_until_next_pacific_midnight() {
            let latch = latched_at(PACIFIC_FORENOON);

            assert_eq!(
                latch.exhausted_until(),
                Some(SystemTime::from(NEXT_PACIFIC_MIDNIGHT))
            );
            assert!(latch.holds_at(NEXT_PACIFIC_MIDNIGHT - NANO));
        }

        #[test]
        fn releases_when_checked_at_reset_instant() {
            let latch = latched_at(PACIFIC_FORENOON);

            let held = latch.holds_at(NEXT_PACIFIC_MIDNIGHT);

            assert_eq!((held, latch.exhausted_until()), (false, None));
        }

        #[test]
        fn does_not_hold_when_never_latched() {
            assert!(!QuotaLatch::default().holds_at(PACIFIC_FORENOON));
        }

        #[test]
        fn relatching_keeps_later_reset() {
            let latch = latched_at(PACIFIC_FORENOON + time::Duration::days(1));

            latch.latch(PACIFIC_FORENOON);

            assert_eq!(
                latch.exhausted_until(),
                Some(SystemTime::from(
                    NEXT_PACIFIC_MIDNIGHT + time::Duration::days(1)
                ))
            );
        }

        #[test]
        fn relatching_on_later_day_extends_hold() {
            let latch = latched_at(PACIFIC_FORENOON);

            latch.latch(PACIFIC_FORENOON + time::Duration::days(1));

            assert!(latch.holds_at(NEXT_PACIFIC_MIDNIGHT + time::Duration::hours(1)));
        }
    }

    mod release_at_reset {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn releases_latch() {
            let latch = latched_at(OffsetDateTime::now_utc());

            latch.release_at_reset().await;

            assert_eq!(latch.exhausted_until(), None);
        }

        #[tokio::test(start_paused = true)]
        async fn keeps_latch_set_again_for_later_day() {
            let now = OffsetDateTime::now_utc();
            let latch = latched_at(now);
            let mut release = std::pin::pin!(latch.release_at_reset());
            assert!(futures::poll!(&mut release).is_pending());

            latch.latch(now + time::Duration::days(1));
            let relatched = latch.exhausted_until();
            release.await;

            assert!(relatched.is_some());
            assert_eq!(latch.exhausted_until(), relatched);
        }

        #[tokio::test(start_paused = true)]
        async fn returns_immediately_when_not_latched() {
            let latch = QuotaLatch::default();
            let mut release = std::pin::pin!(latch.release_at_reset());

            assert!(futures::poll!(&mut release).is_ready());
        }
    }
}
