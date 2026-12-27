use forge_types::RecoverMutex;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

use tokio::time::Instant;

use crate::delivery::rate_window::RateWindow;

const CURRENT_WINDOW: Duration = Duration::from_secs(1);

pub(crate) struct BandwidthTracker {
    outbound_bytes_total: AtomicU64,
    outbound_window: Mutex<RateWindow>,
    peak_bytes_per_second: AtomicU64,
}

impl BandwidthTracker {
    pub(crate) fn new() -> Self {
        Self {
            outbound_bytes_total: AtomicU64::new(0),
            outbound_window: Mutex::new(RateWindow::new(CURRENT_WINDOW)),
            peak_bytes_per_second: AtomicU64::new(0),
        }
    }

    pub(crate) fn record(&self, bytes: u64) {
        self.outbound_bytes_total
            .fetch_add(bytes, Ordering::Relaxed);
        let now = Instant::now();
        let current = {
            let mut window = self.outbound_window.lock_recover();
            window.push(now, bytes);
            window.total_at(now)
        };
        self.peak_bytes_per_second
            .fetch_max(current, Ordering::Relaxed);
    }

    pub(crate) fn current_bytes_per_second(&self) -> u64 {
        self.outbound_window.lock_recover().total_at(Instant::now())
    }

    pub(crate) fn peak_bytes_per_second(&self) -> u64 {
        self.peak_bytes_per_second.load(Ordering::Relaxed)
    }

    pub(crate) fn total(&self) -> u64 {
        self.outbound_bytes_total.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn total_sums_recorded_bytes() {
        let tracker = BandwidthTracker::new();
        tracker.record(500);
        tracker.record(300);

        assert_eq!(tracker.total(), 800);
    }

    #[tokio::test(start_paused = true)]
    async fn current_rate_counts_only_bytes_of_last_second() {
        let tracker = BandwidthTracker::new();
        tracker.record(1000);
        tokio::time::advance(Duration::from_millis(1500)).await;
        tracker.record(5);
        tracker.record(7);

        assert_eq!(tracker.current_bytes_per_second(), 12);
    }

    #[tokio::test(start_paused = true)]
    async fn peak_rate_never_decreases_after_smaller_burst() {
        let tracker = BandwidthTracker::new();
        for _ in 0..60 {
            tracker.record(1000);
        }
        tokio::time::advance(Duration::from_secs(2)).await;

        tracker.record(1);

        assert_eq!(tracker.peak_bytes_per_second(), 60_000);
    }
}
