use crate::bus_tunables::BusTunables;
use crate::delivery::{
    CriticalSink, CriticalSinks, CriticalSubscription, EVENT_LOG, LaneTable, UNNAMED_OBSERVER,
};
use crate::delivery_loss::{ConsumerLossCounters, DeliveryTier, LossLedger, LossWatch};
use crate::error::BusError;
use crate::event_log_writer::EventLogSink;
use crate::event_ring::EventRing;
use crate::persist_batch::{BarrierAck, BatchPolicy, FlushTicket, run_batched};
use arc_swap::ArcSwap;
use async_trait::async_trait;
use forge_events::{
    Event, EventChannel, EventObserver, EventPublisher, EventSubscription, LagRecorder,
};
use forge_registry::TriggerRegistry;
use forge_storage::EventLogRepo;
use forge_types::{DataOrigin, EventId, PlatformId, RecoverMutex, RehearsalKind};
use futures_util::FutureExt;
use futures_util::future::Shared;
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use time::OffsetDateTime;
use tokio::sync::{mpsc, oneshot, watch};

pub trait EventStamp: Send + Sync {
    fn stamp(&self, event: &mut Event);
}

pub struct EventBus {
    observers: EventChannel,
    ring: Mutex<EventRing>,
    lanes: ArcSwap<LaneTable>,
    critical: CriticalSinks,
    loss: Arc<LossLedger>,
    priority_capacity: usize,
    bulk_capacity: usize,
    total_published: AtomicU64,
    event_log: Arc<dyn EventLogRepo>,
    batch_policy: BatchPolicy,
    run_history_capacity: usize,
    flush_stop: watch::Sender<bool>,
    flush_abandon: watch::Sender<bool>,
    abandoned_rows: Arc<AtomicU64>,
    flushes: Mutex<Vec<Shared<oneshot::Receiver<()>>>>,
    barriers: Mutex<Vec<mpsc::UnboundedSender<BarrierAck>>>,
    stamps: Vec<Box<dyn EventStamp>>,
    held_lineages: Mutex<HashMap<EventId, Lineage>>,
}

#[derive(Clone, Copy)]
struct Lineage {
    depth: u16,
    replay: bool,
    rehearsal: bool,
    data_origin: DataOrigin,
    platform_sourced: bool,
}

impl Lineage {
    fn of(event: &Event) -> Self {
        Self {
            depth: event.causation_depth,
            replay: event.replay,
            rehearsal: event.is_rehearsal(),
            data_origin: event.data_origin,
            platform_sourced: event.source.to_platform_id().is_some(),
        }
    }

    fn inheriting(self, parent: Self) -> Self {
        Self {
            depth: self.depth.max(parent.depth),
            replay: self.replay || parent.replay,
            rehearsal: self.rehearsal || parent.rehearsal,
            data_origin: if self.platform_sourced {
                self.data_origin
            } else {
                parent.data_origin
            },
            platform_sourced: self.platform_sourced,
        }
    }

    fn stamp(self, event: &mut Event) {
        event.replay = self.replay;
        event.data_origin = self.data_origin;
        if self.rehearsal && !event.is_rehearsal() {
            event.mark_test_in_object_payload();
        }
    }

    fn rehearsal_kind(self) -> Option<RehearsalKind> {
        if self.replay {
            Some(RehearsalKind::Replay)
        } else if self.rehearsal {
            Some(RehearsalKind::TestRun)
        } else {
            None
        }
    }
}

pub struct LineageHold<'a> {
    bus: &'a EventBus,
    event_id: EventId,
}

impl Drop for LineageHold<'_> {
    fn drop(&mut self) {
        self.bus.held_lineages.lock_recover().remove(&self.event_id);
    }
}

#[derive(Default)]
pub struct EventBusConfig {
    pub config: BusTunables,
    pub stamps: Vec<Box<dyn EventStamp>>,
}

impl EventObserver for EventBus {
    fn observe(&self, consumer: &'static str) -> EventSubscription {
        self.subscribe_observer(consumer)
    }
}

impl EventBus {
    pub fn new(event_log: Arc<dyn EventLogRepo>, setup: EventBusConfig) -> Arc<Self> {
        let EventBusConfig { config, stamps } = setup;
        Arc::new(Self {
            observers: EventChannel::new(config.bus_observer_capacity),
            ring: Mutex::new(EventRing::new(config.bus_ring_retention)),
            lanes: ArcSwap::from_pointee(LaneTable::default()),
            critical: CriticalSinks::new(),
            loss: LossLedger::new(),
            priority_capacity: config.critical_priority_capacity,
            bulk_capacity: config.critical_bulk_capacity,
            total_published: AtomicU64::new(0),
            event_log,
            batch_policy: BatchPolicy::from_config(&config),
            run_history_capacity: config.run_history_capacity.max(1),
            flush_stop: watch::channel(false).0,
            flush_abandon: watch::channel(false).0,
            abandoned_rows: Arc::new(AtomicU64::new(0)),
            flushes: Mutex::new(Vec::new()),
            barriers: Mutex::new(Vec::new()),
            stamps,
            held_lineages: Mutex::new(HashMap::new()),
        })
    }

    pub fn publish(&self, event: Event) {
        self.publish_tracked(event, false);
    }

    pub fn publish_held(&self, event: Event) -> LineageHold<'_> {
        let event_id = event.id;
        self.publish_tracked(event, true);
        LineageHold {
            bus: self,
            event_id,
        }
    }

    fn publish_tracked(&self, mut event: Event, hold_lineage: bool) {
        let lanes = self.lanes.load();
        let (event, transient) = {
            let mut ring = self.ring.lock_recover();
            let lineage = self.lineage_with_parent(&event, &ring);
            event.causation_depth = lineage.depth;
            lineage.stamp(&mut event);
            for stamp in &self.stamps {
                stamp.stamp(&mut event);
            }
            if hold_lineage {
                self.held_lineages.lock_recover().insert(event.id, lineage);
            }
            let event = Arc::new(event);
            let transient = lanes.is_transient(&event, &ring);
            ring.push(Arc::clone(&event));
            (event, transient)
        };
        let lane = lanes.lane_of(&event);
        self.critical.deliver(&event, lane, transient);
        self.observers.send(event);
        self.total_published.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record(&self, mut event: Event) {
        let mut ring = self.ring.lock_recover();
        self.lineage_with_parent(&event, &ring).stamp(&mut event);
        ring.push(Arc::new(event));
    }

    pub fn declare_lanes(&self, registry: &TriggerRegistry) {
        self.lanes
            .store(Arc::new(LaneTable::from_registry(registry)));
    }

    #[cfg(test)]
    pub(crate) fn lane_of(&self, event: &Event) -> forge_events::DeliveryLane {
        self.lanes.load().lane_of(event)
    }

    pub fn subscribe(&self) -> EventSubscription {
        self.subscribe_observer(UNNAMED_OBSERVER)
    }

    pub fn subscribe_observer(&self, consumer: &'static str) -> EventSubscription {
        self.observers
            .subscribe_recording(self.loss.counters(consumer, DeliveryTier::Observer))
    }

    pub fn relay_lag(&self, consumer: &'static str) -> Arc<dyn LagRecorder> {
        self.loss.counters(consumer, DeliveryTier::Observer)
    }

    pub fn subscribe_critical(&self, consumer: &'static str) -> CriticalSubscription {
        let (sink, subscription) = self.open_critical(consumer);
        self.critical.add(sink);
        subscription
    }

    fn subscribe_critical_durable(&self, consumer: &'static str) -> CriticalSubscription {
        let (sink, subscription) = self.open_critical(consumer);
        self.critical.add(sink.durable_only());
        subscription
    }

    fn open_critical(&self, consumer: &'static str) -> (CriticalSink, CriticalSubscription) {
        CriticalSink::open(
            self.priority_capacity,
            self.bulk_capacity,
            self.loss.counters(consumer, DeliveryTier::Critical),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn loss_report(&self) -> Vec<crate::ConsumerLoss> {
        self.loss.report()
    }

    pub fn watch_loss(&self) -> LossWatch {
        self.loss.watch()
    }

    pub fn lookup(&self, event_id: EventId) -> Option<Event> {
        self.ring
            .lock_recover()
            .get(event_id)
            .map(|event| Event::clone(event))
    }

    pub fn causation_depth(&self, event_id: EventId) -> u16 {
        let ring = self.ring.lock_recover();
        self.lineage_of(event_id, &ring)
            .map_or(0, |lineage| lineage.depth)
    }

    pub fn rehearsal_of(&self, event_id: EventId) -> Option<RehearsalKind> {
        let ring = self.ring.lock_recover();
        self.lineage_of(event_id, &ring)
            .and_then(Lineage::rehearsal_kind)
    }

    pub fn data_origin_of(&self, event_id: EventId) -> DataOrigin {
        let ring = self.ring.lock_recover();
        self.lineage_of(event_id, &ring)
            .map_or(DataOrigin::Unattributed, |lineage| lineage.data_origin)
    }

    pub fn hold_lineage(&self, event: &Event) -> LineageHold<'_> {
        let ring = self.ring.lock_recover();
        let lineage = self.lineage_with_parent(event, &ring);
        self.held_lineages.lock_recover().insert(event.id, lineage);
        LineageHold {
            bus: self,
            event_id: event.id,
        }
    }

    fn lineage_with_parent(&self, event: &Event, ring: &EventRing) -> Lineage {
        let own = Lineage::of(event);
        match event
            .caused_by
            .and_then(|parent| self.lineage_of(parent, ring))
        {
            Some(parent) => own.inheriting(parent),
            None => own,
        }
    }

    fn lineage_of(&self, event_id: EventId, ring: &EventRing) -> Option<Lineage> {
        let held = self.held_lineages.lock_recover().get(&event_id).copied();
        held.or_else(|| ring.get(event_id).map(|event| Lineage::of(event)))
    }

    pub fn forget_platform(&self, platform: PlatformId, published_before: OffsetDateTime) -> usize {
        self.ring.lock_recover().discard_where(|event| {
            event.data_origin.is_erased_with(platform) && event.timestamp < published_before
        })
    }

    pub fn recent(&self, limit: usize) -> Vec<Event> {
        self.ring
            .lock_recover()
            .iter()
            .rev()
            .take(limit)
            .map(|event| Event::clone(event))
            .collect()
    }

    pub async fn recent_since(&self, limit: usize, since: Option<EventId>) -> Vec<Event> {
        let since_id = match since {
            None => return self.recent(limit),
            Some(id) => id,
        };

        let ring_result = {
            let ring = self.ring.lock_recover();
            ring.position(since_id).map(|pos| {
                ring.after(pos)
                    .rev()
                    .take(limit)
                    .map(|event| Event::clone(event))
                    .collect::<Vec<Event>>()
            })
        };

        if let Some(events) = ring_result {
            return events;
        }

        match self.event_log.recent_since(limit, Some(since_id)).await {
            Ok(events) => events,
            Err(error) => {
                tracing::warn!(%error, "event log read failed; returning no older events");
                Vec::new()
            }
        }
    }

    pub async fn replay_and_publish(&self, event_id: EventId) -> Result<(), BusError> {
        let original = match self.lookup(event_id) {
            Some(e) => e,
            None => self
                .event_log
                .get(event_id)
                .await
                .map_err(BusError::Storage)?
                .ok_or(BusError::EventNotFound(event_id))?,
        };

        let replayed = Event {
            id: EventId::new(),
            source: original.source,
            kind: original.kind,
            timestamp: OffsetDateTime::now_utc(),
            payload: original.payload,
            caused_by: original.caused_by,
            replay: true,
            causation_depth: 0,
            data_origin: original.data_origin,
            severity: original.severity,
        };

        self.publish(replayed);
        Ok(())
    }

    pub fn spawn_flush_task(bus: Arc<Self>) {
        let subscription = bus.subscribe_critical_durable(EVENT_LOG);
        let sink = EventLogSink::new(
            Arc::clone(&bus.event_log),
            bus.loss.counters(EVENT_LOG, DeliveryTier::Critical),
        );
        tokio::spawn(run_batched(
            subscription,
            sink,
            bus.batch_policy,
            bus.flush_ticket(),
        ));
    }

    pub fn batch_policy(&self) -> BatchPolicy {
        self.batch_policy
    }

    pub fn run_history_capacity(&self) -> usize {
        self.run_history_capacity
    }

    pub fn loss_counters(
        &self,
        consumer: &'static str,
        tier: DeliveryTier,
    ) -> Arc<ConsumerLossCounters> {
        self.loss.counters(consumer, tier)
    }

    pub fn flush_ticket(&self) -> FlushTicket {
        let (done, finished) = oneshot::channel();
        self.flushes.lock_recover().push(finished.shared());
        let (barrier, barriers) = mpsc::unbounded_channel();
        self.barriers.lock_recover().push(barrier);
        FlushTicket::new(self.flush_stop.subscribe(), done)
            .abandonable(
                self.flush_abandon.subscribe(),
                Arc::clone(&self.abandoned_rows),
            )
            .answering(barriers)
    }

    pub async fn persist_published(&self) {
        let acknowledged: Vec<oneshot::Receiver<()>> = {
            let mut barriers = self.barriers.lock_recover();
            barriers.retain(|barrier| !barrier.is_closed());
            barriers
                .iter()
                .filter_map(|barrier| {
                    let (ack, acknowledged) = oneshot::channel();
                    barrier.send(BarrierAck(ack)).ok().map(|()| acknowledged)
                })
                .collect()
        };
        futures_util::future::join_all(acknowledged).await;
    }

    pub fn shutdown(&self) {
        self.flush_stop.send_replace(true);
        for entry in self.loss.report() {
            if entry.loss.total() > 0 {
                tracing::warn!(
                    consumer = entry.consumer,
                    tier = ?entry.tier,
                    priority_dropped = entry.loss.priority_dropped,
                    bulk_dropped = entry.loss.bulk_dropped,
                    skipped = entry.loss.skipped,
                    unwritten = entry.loss.unwritten,
                    "event loss since start"
                );
            }
        }
    }

    pub async fn await_flush(&self) {
        let pending: Vec<Shared<oneshot::Receiver<()>>> = self.flushes.lock_recover().clone();
        futures_util::future::join_all(pending).await;
    }

    pub async fn abandon_flush(&self) -> u64 {
        self.flush_abandon.send_replace(true);
        self.await_flush().await;
        self.abandoned_rows.load(Ordering::Relaxed)
    }
}

impl EventPublisher for EventBus {
    fn publish(&self, event: Event) {
        EventBus::publish(self, event);
    }
}

#[async_trait]
pub trait EventHistory: EventPublisher + EventObserver {
    async fn recent_since(&self, limit: usize, since: Option<EventId>) -> Vec<Event>;
    async fn replay_and_publish(&self, event_id: EventId) -> Result<(), BusError>;
}

#[async_trait]
impl EventHistory for EventBus {
    async fn recent_since(&self, limit: usize, since: Option<EventId>) -> Vec<Event> {
        EventBus::recent_since(self, limit, since).await
    }

    async fn replay_and_publish(&self, event_id: EventId) -> Result<(), BusError> {
        EventBus::replay_and_publish(self, event_id).await
    }
}

const _: () = {
    fn assert_send_sync<T: Send + Sync>() {}
    let _ = assert_send_sync::<EventBus>;
};
