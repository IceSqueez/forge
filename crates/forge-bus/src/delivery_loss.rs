use forge_types::RecoverMutex;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use forge_events::{DeliveryLane, LagRecorder};
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeliveryTier {
    Critical,
    Observer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LossCount {
    pub priority_dropped: u64,
    pub bulk_dropped: u64,
    pub skipped: u64,
    pub unwritten: u64,
}

impl LossCount {
    pub fn total(&self) -> u64 {
        self.priority_dropped + self.bulk_dropped + self.skipped + self.unwritten
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsumerLoss {
    pub consumer: &'static str,
    pub tier: DeliveryTier,
    pub loss: LossCount,
}

#[derive(Default)]
struct LaneLoss {
    dropped: AtomicU64,
    overflowing: AtomicBool,
}

pub struct ConsumerLossCounters {
    consumer: &'static str,
    tier: DeliveryTier,
    priority: LaneLoss,
    bulk: LaneLoss,
    skipped: AtomicU64,
    unwritten: AtomicU64,
    changed: Arc<watch::Sender<u64>>,
}

impl ConsumerLossCounters {
    pub fn lane_dropped(&self, lane: DeliveryLane) {
        let counter = self.lane(lane);
        let dropped = counter.dropped.fetch_add(1, Ordering::Relaxed) + 1;
        if !counter.overflowing.swap(true, Ordering::Relaxed) {
            match lane {
                DeliveryLane::Priority => tracing::error!(
                    consumer = self.consumer,
                    dropped,
                    "a lossless consumer's priority lane is full; priority events are being dropped"
                ),
                DeliveryLane::Bulk => tracing::warn!(
                    consumer = self.consumer,
                    dropped,
                    "a lossless consumer fell behind; bulk events are being dropped"
                ),
            }
        }
        self.notify();
    }

    pub(crate) fn is_overflowing(&self, lane: DeliveryLane) -> bool {
        self.lane(lane).overflowing.load(Ordering::Relaxed)
    }

    pub(crate) fn lane_recovered(&self, lane: DeliveryLane) {
        let counter = self.lane(lane);
        if counter.overflowing.swap(false, Ordering::Relaxed) {
            tracing::warn!(
                consumer = self.consumer,
                lane = ?lane,
                dropped = counter.dropped.load(Ordering::Relaxed),
                "a lossless consumer caught up; its lane accepts events again"
            );
        }
    }

    pub fn unwritten(&self, lost: u64) {
        if lost == 0 {
            return;
        }
        self.unwritten.fetch_add(lost, Ordering::Relaxed);
        self.notify();
    }

    fn lane(&self, lane: DeliveryLane) -> &LaneLoss {
        match lane {
            DeliveryLane::Priority => &self.priority,
            DeliveryLane::Bulk => &self.bulk,
        }
    }

    fn notify(&self) {
        self.changed
            .send_modify(|version| *version = version.wrapping_add(1));
    }

    fn snapshot(&self) -> ConsumerLoss {
        ConsumerLoss {
            consumer: self.consumer,
            tier: self.tier,
            loss: LossCount {
                priority_dropped: self.priority.dropped.load(Ordering::Relaxed),
                bulk_dropped: self.bulk.dropped.load(Ordering::Relaxed),
                skipped: self.skipped.load(Ordering::Relaxed),
                unwritten: self.unwritten.load(Ordering::Relaxed),
            },
        }
    }
}

impl LagRecorder for ConsumerLossCounters {
    fn lagged(&self, skipped: u64) {
        self.skipped.fetch_add(skipped, Ordering::Relaxed);
        self.notify();
    }
}

pub(crate) struct LossLedger {
    consumers: Mutex<BTreeMap<(&'static str, DeliveryTier), Arc<ConsumerLossCounters>>>,
    changed: Arc<watch::Sender<u64>>,
}

impl LossLedger {
    pub(crate) fn new() -> Arc<Self> {
        let (changed, _) = watch::channel(0);
        Arc::new(Self {
            consumers: Mutex::new(BTreeMap::new()),
            changed: Arc::new(changed),
        })
    }

    pub(crate) fn counters(
        &self,
        consumer: &'static str,
        tier: DeliveryTier,
    ) -> Arc<ConsumerLossCounters> {
        let mut consumers = self.consumers.lock_recover();
        Arc::clone(consumers.entry((consumer, tier)).or_insert_with(|| {
            Arc::new(ConsumerLossCounters {
                consumer,
                tier,
                priority: LaneLoss::default(),
                bulk: LaneLoss::default(),
                skipped: AtomicU64::new(0),
                unwritten: AtomicU64::new(0),
                changed: Arc::clone(&self.changed),
            })
        }))
    }

    pub(crate) fn report(&self) -> Vec<ConsumerLoss> {
        self.consumers
            .lock_recover()
            .values()
            .map(|counters| counters.snapshot())
            .collect()
    }

    pub(crate) fn watch(self: &Arc<Self>) -> LossWatch {
        LossWatch {
            changed: self.changed.subscribe(),
            ledger: Arc::downgrade(self),
        }
    }
}

pub struct LossWatch {
    changed: watch::Receiver<u64>,
    ledger: Weak<LossLedger>,
}

impl LossWatch {
    pub fn current(&self) -> Vec<ConsumerLoss> {
        self.ledger
            .upgrade()
            .map(|ledger| ledger.report())
            .unwrap_or_default()
    }

    pub async fn changed(&mut self) -> Option<Vec<ConsumerLoss>> {
        self.changed.changed().await.ok()?;
        self.changed.borrow_and_update();
        Some(self.ledger.upgrade()?.report())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn total_sums_every_loss_kind() {
        let loss = LossCount {
            priority_dropped: 1,
            bulk_dropped: 2,
            skipped: 4,
            unwritten: 8,
        };

        assert_eq!(loss.total(), 15);
    }
}
