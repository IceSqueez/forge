use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::delivery::bandwidth::BandwidthTracker;

pub(crate) struct ServerInfo {
    pub(crate) version: &'static str,
    pub(crate) started_at: OffsetDateTime,
    pub(crate) available_platforms: BTreeSet<PlatformId>,
    pub(crate) bandwidth: Arc<BandwidthTracker>,
    pub(crate) http_requests_total: AtomicU64,
    pub(crate) events_out_total: AtomicU64,
    pub(crate) dropped_events_total: AtomicU64,
}

impl ServerInfo {
    pub(crate) fn serving(available_platforms: BTreeSet<PlatformId>) -> Arc<Self> {
        Arc::new(Self {
            version: env!("CARGO_PKG_VERSION"),
            started_at: OffsetDateTime::now_utc(),
            available_platforms,
            bandwidth: Arc::new(BandwidthTracker::new()),
            http_requests_total: AtomicU64::new(0),
            events_out_total: AtomicU64::new(0),
            dropped_events_total: AtomicU64::new(0),
        })
    }

    pub(crate) fn record_http_request(&self) {
        self.http_requests_total.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn record_event_out(&self) {
        self.events_out_total.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn record_dropped_events(&self, count: u64) {
        self.dropped_events_total
            .fetch_add(count, Ordering::Relaxed);
    }

    pub(crate) fn http_requests(&self) -> u64 {
        self.http_requests_total.load(Ordering::Relaxed)
    }

    pub(crate) fn events_out(&self) -> u64 {
        self.events_out_total.load(Ordering::Relaxed)
    }

    pub(crate) fn dropped_events(&self) -> u64 {
        self.dropped_events_total.load(Ordering::Relaxed)
    }

    pub(crate) fn uptime_seconds(&self) -> i64 {
        (OffsetDateTime::now_utc() - self.started_at).whole_seconds()
    }
}
