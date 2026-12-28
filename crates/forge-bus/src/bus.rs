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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NullEventLogRepo;
    use forge_events::EventSource;
    use forge_storage::DataProvider;
    use forge_storage::StorageError;
    use forge_storage_sqlite::SqliteBackend;
    use forge_storage_sqlite::test_support::{Sandboxed, sandboxed_backend};
    use forge_types::PlatformId;
    use rstest::rstest;
    use std::sync::Arc;
    use std::time::Duration;

    const CHANNEL_CAP: usize = 16;
    const RING_CAP: usize = 64;

    fn null_bus() -> Arc<EventBus> {
        bus_with_caps(Arc::new(NullEventLogRepo), CHANNEL_CAP, RING_CAP)
    }

    fn bus_with_caps(
        event_log: Arc<dyn EventLogRepo>,
        observer_capacity: usize,
        ring_retention: usize,
    ) -> Arc<EventBus> {
        let config = BusTunables {
            bus_observer_capacity: observer_capacity,
            bus_ring_retention: ring_retention,
            ..BusTunables::default()
        };
        EventBus::new(
            event_log,
            crate::EventBusConfig {
                config,
                ..crate::EventBusConfig::default()
            },
        )
    }

    fn core_event(kind: &str) -> Event {
        Event::new(EventSource::Core, kind, serde_json::Value::Null)
    }

    struct BackedEventLog(Arc<SqliteBackend>);

    #[async_trait]
    impl EventLogRepo for BackedEventLog {
        async fn insert_batch(&self, events: &[Arc<Event>]) -> Result<(), StorageError> {
            self.0.event_log_repo().insert_batch(events).await
        }

        async fn get(&self, id: EventId) -> Result<Option<Event>, StorageError> {
            self.0.event_log_repo().get(id).await
        }

        async fn recent_since(
            &self,
            limit: usize,
            since: Option<EventId>,
        ) -> Result<Vec<Event>, StorageError> {
            self.0.event_log_repo().recent_since(limit, since).await
        }

        async fn events_of_kinds_since(
            &self,
            kinds: &[String],
            since: time::OffsetDateTime,
        ) -> Result<Vec<Event>, StorageError> {
            self.0
                .event_log_repo()
                .events_of_kinds_since(kinds, since)
                .await
        }
    }

    async fn backed_bus_with_caps(
        channel_cap: usize,
        ring_cap: usize,
    ) -> (Arc<EventBus>, Sandboxed<Arc<SqliteBackend>>) {
        let backend = sandboxed_backend().await.map(Arc::new);
        let event_log: Arc<dyn EventLogRepo> = Arc::new(BackedEventLog(Arc::clone(&backend)));
        let bus = bus_with_caps(event_log, channel_cap, ring_cap);
        (bus, backend)
    }

    fn published_ids(bus: &EventBus, count: usize) -> Vec<EventId> {
        (0..count)
            .map(|i| {
                let event = core_event(&format!("ev.{i}"));
                let id = event.id;
                bus.publish(event);
                id
            })
            .collect()
    }

    fn ids_of(events: &[Event]) -> Vec<EventId> {
        events.iter().map(|event| event.id).collect()
    }

    async fn insert_into_event_log(backend: &SqliteBackend, event: &Event) {
        backend
            .event_log_repo()
            .insert_batch(&[Arc::new(event.clone())])
            .await
            .unwrap();
    }

    mod publish {
        use super::*;

        #[tokio::test]
        async fn subscriber_receives_published_event() {
            let bus = null_bus();
            let mut sub = bus.subscribe();
            let ev = core_event("action.start");
            let expected_id = ev.id;

            bus.publish(ev);

            assert_eq!(sub.recv().await.unwrap().id, expected_id);
        }

        #[tokio::test]
        async fn every_subscriber_receives_same_event() {
            let bus = null_bus();
            let mut sub_a = bus.subscribe();
            let mut sub_b = bus.subscribe();
            let ev = core_event("queue.paused");
            let expected_id = ev.id;

            bus.publish(ev);

            assert_eq!(
                (
                    sub_a.recv().await.unwrap().id,
                    sub_b.recv().await.unwrap().id
                ),
                (expected_id, expected_id)
            );
        }

        #[test]
        fn published_event_is_in_ring_before_any_subscriber_can_receive_it() {
            let bus = null_bus();
            let mut rx = bus.subscribe();
            let ring_guard = bus.ring.lock().unwrap();
            let publisher = {
                let bus = Arc::clone(&bus);
                std::thread::spawn(move || bus.publish(core_event("ordering.probe")))
            };

            let deadline = std::time::Instant::now() + Duration::from_millis(50);
            let mut received_before_ring = false;
            while std::time::Instant::now() < deadline {
                if matches!(rx.try_recv(), Ok(Some(_))) {
                    received_before_ring = true;
                    break;
                }
                std::thread::yield_now();
            }
            drop(ring_guard);
            publisher.join().unwrap();

            assert!(!received_before_ring);
        }

        #[test]
        fn ring_holds_at_most_its_retention() {
            let bus = null_bus();

            published_ids(&bus, RING_CAP + 5);

            assert_eq!(bus.recent(RING_CAP + 5).len(), RING_CAP);
        }
    }

    mod lookup {
        use super::*;

        #[test]
        fn returns_stored_event_by_id() {
            let bus = null_bus();
            let ev = core_event("action.done");
            let id = ev.id;
            bus.publish(ev);

            assert_eq!(bus.lookup(id).map(|event| event.id), Some(id));
        }

        #[test]
        fn returns_none_for_unknown_id() {
            assert!(null_bus().lookup(EventId::new()).is_none());
        }
    }

    mod record {
        use super::*;

        #[test]
        fn does_not_broadcast_to_subscribers() {
            let bus = null_bus();
            let mut sub = bus.subscribe();

            bus.record(core_event("silent.record"));

            assert!(matches!(sub.try_recv(), Ok(None)));
        }

        #[test]
        fn keeps_event_in_ring() {
            let bus = null_bus();
            let ev = core_event("recorded.candidate");
            let id = ev.id;

            bus.record(ev);

            assert_eq!(bus.lookup(id).map(|e| e.id), Some(id));
        }

        #[tokio::test]
        async fn replay_of_recorded_event_delivers_replayed_copy() {
            let bus = null_bus();
            let mut rx = bus.subscribe();
            let ev = core_event("trigger.candidate");
            let id = ev.id;
            bus.record(ev);

            bus.replay_and_publish(id).await.unwrap();

            let first = rx.try_recv().unwrap().unwrap();
            assert_eq!(
                (first.replay, first.kind.as_str()),
                (true, "trigger.candidate")
            );
        }
    }

    mod recent {
        use super::*;

        #[test]
        fn returns_newest_first_up_to_limit() {
            let bus = null_bus();
            let ids = published_ids(&bus, 5);

            assert_eq!(ids_of(&bus.recent(3)), vec![ids[4], ids[3], ids[2]]);
        }
    }

    mod recent_since {
        use super::*;

        #[tokio::test]
        async fn without_anchor_matches_recent() {
            let bus = null_bus();
            published_ids(&bus, 7);

            assert_eq!(
                ids_of(&bus.recent_since(5, None).await),
                ids_of(&bus.recent(5))
            );
        }

        #[tokio::test]
        async fn anchor_in_ring_returns_newer_events_newest_first() {
            let bus = null_bus();
            let ids = published_ids(&bus, 5);

            let result = bus.recent_since(100, Some(ids[2])).await;

            assert_eq!(ids_of(&result), vec![ids[4], ids[3]]);
        }

        #[tokio::test]
        async fn anchor_at_newest_event_returns_empty() {
            let bus = null_bus();
            let ids = published_ids(&bus, 3);

            assert!(bus.recent_since(100, Some(ids[2])).await.is_empty());
        }

        #[tokio::test]
        async fn limit_keeps_newest_events_within_ring() {
            let bus = null_bus();
            let ids = published_ids(&bus, 6);

            let result = bus.recent_since(2, Some(ids[0])).await;

            assert_eq!(ids_of(&result), vec![ids[5], ids[4]]);
        }

        #[tokio::test]
        async fn evicted_anchor_falls_back_to_event_log() {
            let (bus, backend) = backed_bus_with_caps(64, 2).await;
            let events: Vec<Event> = ["ev.first", "ev.second", "ev.third"]
                .into_iter()
                .zip(1_000_000..)
                .map(|(kind, unix)| {
                    let mut event = core_event(kind);
                    event.timestamp = time::OffsetDateTime::from_unix_timestamp(unix).unwrap();
                    event
                })
                .collect();
            let ids = ids_of(&events);
            for event in events {
                insert_into_event_log(&backend, &event).await;
                bus.publish(event);
            }
            assert!(bus.lookup(ids[0]).is_none());

            let result = bus.recent_since(100, Some(ids[0])).await;

            assert_eq!(ids_of(&result), vec![ids[2], ids[1]]);
        }
    }

    mod replay_and_publish {
        use super::*;

        #[tokio::test]
        async fn ring_held_event_republishes_as_replay_with_fresh_id() {
            let bus = null_bus();
            let mut sub = bus.subscribe();
            let original = core_event("action.start");
            let original_id = original.id;
            bus.publish(original);
            sub.recv().await.unwrap();

            bus.replay_and_publish(original_id).await.unwrap();
            let replayed = sub.recv().await.unwrap();

            assert_eq!(
                (
                    replayed.replay,
                    replayed.id != original_id,
                    replayed.kind.as_str()
                ),
                (true, true, "action.start")
            );
        }

        #[tokio::test]
        async fn evicted_event_is_read_back_from_event_log() {
            let (bus, backend) = backed_bus_with_caps(64, 2).await;
            let mut sub = bus.subscribe();
            let first = core_event("ev.first");
            let first_id = first.id;
            for event in [first, core_event("ev.second"), core_event("ev.third")] {
                insert_into_event_log(&backend, &event).await;
                bus.publish(event);
                sub.recv().await.unwrap();
            }
            assert!(bus.lookup(first_id).is_none());

            bus.replay_and_publish(first_id).await.unwrap();
            let replayed = sub.recv().await.unwrap();

            assert_eq!(
                (
                    replayed.replay,
                    replayed.id != first_id,
                    replayed.kind.as_str()
                ),
                (true, true, "ev.first")
            );
        }

        #[tokio::test]
        async fn returns_event_not_found_for_unknown_id() {
            let bus = null_bus();
            let ghost_id = EventId::new();

            let result = bus.replay_and_publish(ghost_id).await;

            assert!(matches!(result, Err(BusError::EventNotFound(id)) if id == ghost_id));
        }

        #[tokio::test]
        async fn replayed_event_takes_its_parents_depth_not_its_own() {
            let bus = null_bus();
            let mut sub = bus.subscribe();
            let trigger = child_of(&core_event("twitch.chat"), "subaction.run", 2);
            let start = child_of(&trigger, "action.start", 3);
            let start_id = start.id;
            bus.publish(trigger);
            bus.publish(start);
            while let Ok(Some(_)) = sub.try_recv() {}

            bus.replay_and_publish(start_id).await.unwrap();
            let replayed = sub.recv().await.unwrap();

            assert_eq!(replayed.causation_depth, 2);
        }

        #[tokio::test]
        async fn ring_held_event_keeps_its_severity() {
            let bus = null_bus();
            let mut sub = bus.subscribe();
            let mut original = core_event("chat.send.failed");
            original.severity = forge_events::EventSeverity::Warning;
            let original_id = original.id;
            bus.publish(original);
            sub.recv().await.unwrap();

            bus.replay_and_publish(original_id).await.unwrap();
            let replayed = sub.recv().await.unwrap();

            assert_eq!(replayed.severity, forge_events::EventSeverity::Warning);
        }

        #[tokio::test]
        async fn evicted_event_keeps_severity_stored_with_it() {
            let (bus, backend) = backed_bus_with_caps(64, 1).await;
            let mut sub = bus.subscribe();
            let mut stored = core_event("script.failed");
            stored.severity = forge_events::EventSeverity::Failure;
            insert_into_event_log(&backend, &stored).await;

            bus.replay_and_publish(stored.id).await.unwrap();
            let replayed = sub.recv().await.unwrap();

            assert_eq!(replayed.severity, forge_events::EventSeverity::Failure);
        }

        #[tokio::test]
        async fn evicted_event_keeps_origin_stored_with_it() {
            let (bus, backend) = backed_bus_with_caps(64, 1).await;
            let mut sub = bus.subscribe();
            let mut stored = child_of(&core_event("gone.parent"), "action.start", 1);
            stored.data_origin = DataOrigin::Platform(PlatformId::Kick);
            insert_into_event_log(&backend, &stored).await;

            bus.replay_and_publish(stored.id).await.unwrap();
            let replayed = sub.recv().await.unwrap();

            assert_eq!(replayed.data_origin, DataOrigin::Platform(PlatformId::Kick));
        }
    }

    struct FailFirstRepo {
        call_count: AtomicU64,
        stored: Mutex<Vec<Event>>,
    }

    impl FailFirstRepo {
        fn new() -> Self {
            Self {
                call_count: AtomicU64::new(0),
                stored: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl EventLogRepo for FailFirstRepo {
        async fn insert_batch(&self, events: &[Arc<Event>]) -> Result<(), StorageError> {
            if self.call_count.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(StorageError::Connection {
                    reason: "unavailable".to_owned(),
                });
            }
            self.stored
                .lock()
                .unwrap()
                .extend(events.iter().map(|event| (**event).clone()));
            Ok(())
        }

        async fn get(&self, _id: EventId) -> Result<Option<Event>, StorageError> {
            Ok(None)
        }

        async fn recent_since(
            &self,
            limit: usize,
            _since: Option<EventId>,
        ) -> Result<Vec<Event>, StorageError> {
            Ok(self
                .stored
                .lock()
                .unwrap()
                .iter()
                .rev()
                .take(limit)
                .cloned()
                .collect())
        }

        async fn events_of_kinds_since(
            &self,
            _: &[String],
            _: time::OffsetDateTime,
        ) -> Result<Vec<Event>, StorageError> {
            Ok(Vec::new())
        }
    }

    struct RecordingRepo {
        stored: Mutex<Vec<EventId>>,
    }

    impl RecordingRepo {
        fn new() -> Self {
            Self {
                stored: Mutex::new(Vec::new()),
            }
        }

        fn stored_ids(&self) -> Vec<EventId> {
            self.stored.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl EventLogRepo for RecordingRepo {
        async fn insert_batch(&self, events: &[Arc<Event>]) -> Result<(), StorageError> {
            for event in events {
                tokio::task::yield_now().await;
                self.stored.lock().unwrap().push(event.id);
            }
            Ok(())
        }

        async fn get(&self, _id: EventId) -> Result<Option<Event>, StorageError> {
            Ok(None)
        }

        async fn recent_since(
            &self,
            _limit: usize,
            _since: Option<EventId>,
        ) -> Result<Vec<Event>, StorageError> {
            Ok(Vec::new())
        }

        async fn events_of_kinds_since(
            &self,
            _: &[String],
            _: time::OffsetDateTime,
        ) -> Result<Vec<Event>, StorageError> {
            Ok(Vec::new())
        }
    }

    fn recording_bus() -> (Arc<EventBus>, Arc<RecordingRepo>) {
        let repo = Arc::new(RecordingRepo::new());
        let bus = bus_with_caps(
            Arc::clone(&repo) as Arc<dyn EventLogRepo>,
            CHANNEL_CAP,
            RING_CAP,
        );
        (bus, repo)
    }

    mod event_log {
        use super::*;

        async fn flush_with_failing_first_batch() -> (Arc<EventBus>, Arc<FailFirstRepo>) {
            let repo: Arc<FailFirstRepo> = Arc::new(FailFirstRepo::new());
            let bus = bus_with_caps(
                Arc::clone(&repo) as Arc<dyn EventLogRepo>,
                CHANNEL_CAP,
                RING_CAP,
            );
            EventBus::spawn_flush_task(Arc::clone(&bus));
            bus.publish(core_event("err.first"));
            bus.publish(core_event("err.second"));
            bus.publish(core_event("err.third"));
            tokio::task::yield_now().await;
            bus.publish(core_event("ok.fourth"));
            bus.shutdown();
            bus.await_flush().await;
            (bus, repo)
        }

        #[tokio::test]
        async fn counts_failed_batch_as_unwritten() {
            let (bus, _repo) = flush_with_failing_first_batch().await;

            let unwritten: u64 = bus
                .watch_loss()
                .current()
                .iter()
                .filter(|entry| entry.consumer == EVENT_LOG)
                .map(|entry| entry.loss.unwritten)
                .sum();

            assert_eq!(unwritten, 3);
        }

        #[tokio::test]
        async fn stores_batches_after_failed_one() {
            let (_bus, repo) = flush_with_failing_first_batch().await;

            let stored: Vec<String> = repo
                .stored
                .lock()
                .unwrap()
                .iter()
                .map(|event| event.kind.clone())
                .collect();

            assert_eq!(stored, vec!["ok.fourth".to_string()]);
        }
    }

    mod await_flush {
        use super::*;

        #[tokio::test]
        async fn resolves_only_after_shutdown_drain_persists_pending_events() {
            let (bus, repo) = recording_bus();
            EventBus::spawn_flush_task(Arc::clone(&bus));
            let events = [
                core_event("drain.a"),
                core_event("drain.b"),
                core_event("drain.c"),
            ];
            let ids = ids_of(&events);
            for event in events {
                bus.publish(event);
            }
            bus.shutdown();

            tokio::time::timeout(Duration::from_secs(30), bus.await_flush())
                .await
                .unwrap();

            assert_eq!(repo.stored_ids(), ids);
        }

        #[tokio::test]
        async fn returns_immediately_when_flush_task_never_spawned() {
            let bus = null_bus();

            let completed = tokio::time::timeout(Duration::from_secs(30), bus.await_flush()).await;

            assert!(completed.is_ok());
        }

        #[tokio::test]
        async fn second_call_returns_immediately_after_first_consumed_receiver() {
            let (bus, _repo) = recording_bus();
            EventBus::spawn_flush_task(Arc::clone(&bus));
            bus.publish(core_event("second.a"));
            bus.shutdown();
            tokio::time::timeout(Duration::from_secs(30), bus.await_flush())
                .await
                .unwrap();

            let second = tokio::time::timeout(Duration::from_secs(30), bus.await_flush()).await;

            assert!(second.is_ok());
        }
    }

    mod persist_published {
        use super::*;

        #[tokio::test]
        async fn returns_once_every_published_event_is_in_event_log() {
            let (bus, repo) = recording_bus();
            EventBus::spawn_flush_task(Arc::clone(&bus));
            let ids = published_ids(&bus, 3);

            tokio::time::timeout(Duration::from_secs(30), bus.persist_published())
                .await
                .unwrap();

            assert_eq!(repo.stored_ids(), ids);
        }

        #[tokio::test]
        async fn does_not_wait_on_event_log_writer_that_has_exited() {
            let (bus, _repo) = recording_bus();
            EventBus::spawn_flush_task(Arc::clone(&bus));
            bus.shutdown();
            tokio::time::timeout(Duration::from_secs(30), bus.await_flush())
                .await
                .unwrap();

            let persisted =
                tokio::time::timeout(Duration::from_secs(30), bus.persist_published()).await;

            assert!(persisted.is_ok());
        }
    }

    struct StuckEventLog;

    #[async_trait]
    impl EventLogRepo for StuckEventLog {
        async fn insert_batch(&self, _events: &[Arc<Event>]) -> Result<(), StorageError> {
            std::future::pending().await
        }

        async fn get(&self, _id: EventId) -> Result<Option<Event>, StorageError> {
            Ok(None)
        }

        async fn recent_since(
            &self,
            _limit: usize,
            _since: Option<EventId>,
        ) -> Result<Vec<Event>, StorageError> {
            Ok(Vec::new())
        }

        async fn events_of_kinds_since(
            &self,
            _kinds: &[String],
            _since: time::OffsetDateTime,
        ) -> Result<Vec<Event>, StorageError> {
            Ok(Vec::new())
        }
    }

    struct StuckSink;

    impl crate::BatchSink for StuckSink {
        type Item = u32;

        async fn flush(&mut self, _batch: &mut Vec<u32>) {
            std::future::pending::<()>().await;
        }
    }

    mod abandon_flush {
        use super::*;

        #[tokio::test]
        async fn sums_rows_every_stuck_writer_gave_up() {
            let bus = bus_with_caps(Arc::new(StuckEventLog), CHANNEL_CAP, RING_CAP);
            EventBus::spawn_flush_task(Arc::clone(&bus));
            let (rows, intake) = mpsc::channel(CHANNEL_CAP);
            tokio::spawn(run_batched(
                intake,
                StuckSink,
                bus.batch_policy(),
                bus.flush_ticket(),
            ));
            published_ids(&bus, 3);
            for row in 0..2 {
                rows.send(row).await.unwrap();
            }

            bus.shutdown();
            let given_up = tokio::time::timeout(Duration::from_secs(30), bus.abandon_flush())
                .await
                .unwrap();

            assert_eq!(given_up, 5);
        }
    }

    struct MarkingStamp;

    impl EventStamp for MarkingStamp {
        fn stamp(&self, event: &mut Event) {
            event.payload = serde_json::json!({ "stamped": true });
        }
    }

    fn stamping_bus() -> Arc<EventBus> {
        EventBus::new(
            Arc::new(NullEventLogRepo),
            crate::EventBusConfig {
                stamps: vec![Box::new(MarkingStamp)],
                ..crate::EventBusConfig::default()
            },
        )
    }

    fn is_stamped(event: &Event) -> bool {
        event.payload == serde_json::json!({ "stamped": true })
    }

    mod stamp {
        use super::*;

        #[tokio::test]
        async fn applies_before_delivery_to_subscriber() {
            let bus = stamping_bus();
            let mut sub = bus.subscribe();

            bus.publish(core_event("chat.line"));

            let delivered = tokio::time::timeout(Duration::from_secs(30), sub.recv())
                .await
                .unwrap()
                .unwrap();
            assert!(is_stamped(&delivered));
        }

        #[test]
        fn applies_before_event_enters_ring() {
            let bus = stamping_bus();
            let event = core_event("chat.line");
            let id = event.id;

            bus.publish(event);

            assert!(is_stamped(&bus.lookup(id).unwrap()));
        }
    }

    fn observer_loss(bus: &EventBus, consumer: &str) -> Option<u64> {
        bus.watch_loss()
            .current()
            .into_iter()
            .find(|entry| entry.consumer == consumer && entry.tier == DeliveryTier::Observer)
            .map(|entry| entry.loss.skipped)
    }

    mod delivery_loss {
        use super::*;

        #[tokio::test]
        async fn each_lagging_observer_counts_only_events_it_skipped_itself() {
            let bus = null_bus();
            let observer: &dyn EventObserver = bus.as_ref();
            let mut lagging = observer.observe("lagging");
            let mut keeping_up = bus.subscribe_observer("keeping_up");
            let overflow = 6;
            for i in 0..CHANNEL_CAP / 2 {
                bus.publish(core_event(&format!("early.{i}")));
            }
            while let Ok(Some(_)) = keeping_up.try_recv() {}
            for i in 0..CHANNEL_CAP / 2 + overflow {
                bus.publish(core_event(&format!("late.{i}")));
            }

            lagging.next().await;
            keeping_up.next().await;

            assert_eq!(
                (
                    observer_loss(&bus, "lagging"),
                    observer_loss(&bus, "keeping_up")
                ),
                (Some(overflow as u64), Some(0))
            );
        }

        #[tokio::test]
        async fn relay_counts_skips_of_platform_channel_under_its_consumer() {
            let bus = null_bus();
            let platform = EventChannel::new(4);
            let mut relayed = platform.subscribe().recording_lag(bus.relay_lag("relay"));
            for i in 0..10 {
                platform.publish(core_event(&format!("p.{i}")));
            }

            relayed.next().await;

            assert_eq!(observer_loss(&bus, "relay"), Some(6));
        }

        #[tokio::test]
        async fn watch_loss_wakes_with_totals_of_critical_consumer_that_dropped() {
            let config = BusTunables {
                critical_bulk_capacity: 1,
                ..BusTunables::default()
            };
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                crate::EventBusConfig {
                    config,
                    ..crate::EventBusConfig::default()
                },
            );
            let _critical = bus.subscribe_critical("probe");
            let mut watch = bus.watch_loss();
            for _ in 0..3 {
                bus.publish(core_event("action.start"));
            }

            let report = tokio::time::timeout(Duration::from_secs(30), watch.changed())
                .await
                .ok()
                .flatten()
                .unwrap_or_default();

            let dropped = report
                .iter()
                .find(|entry| entry.consumer == "probe")
                .map(|entry| entry.loss.bulk_dropped);
            assert_eq!(dropped, Some(2));
        }
    }

    fn child_of(parent: &Event, kind: &str, own_depth: u16) -> Event {
        let mut child =
            Event::child_of(EventSource::Core, kind, serde_json::Value::Null, parent.id);
        child.causation_depth = own_depth;
        child
    }

    fn published_depth(bus: &EventBus, event: Event) -> u16 {
        let id = event.id;
        bus.publish(event);
        bus.causation_depth(id)
    }

    fn evict_with_fillers(bus: &EventBus) {
        for i in 0..3 {
            bus.publish(core_event(&format!("filler.{i}")));
        }
    }

    mod causation_depth {
        use super::*;

        #[test]
        fn publish_carries_deepest_of_own_or_parent_depth_down_each_branch() {
            let bus = null_bus();
            let root = Event::new(EventSource::Twitch, "twitch.chat", serde_json::Value::Null);
            let first = child_of(&root, "action.start", 1);
            let first_run = child_of(&first, "subaction.run", 0);
            let left = child_of(&first_run, "action.start", 2);
            let left_leaf = child_of(&left, "action.start", 3);
            let left_leaf_run = child_of(&left_leaf, "subaction.run", 0);
            let right = child_of(&first_run, "action.start", 2);
            let right_run = child_of(&right, "subaction.run", 0);
            for event in [root, first, first_run, left, left_leaf, right] {
                bus.publish(event);
            }

            let depths = (
                published_depth(&bus, left_leaf_run),
                published_depth(&bus, right_run),
            );

            assert_eq!(depths, (3, 2));
        }

        #[test]
        fn uncaused_event_after_deep_chain_stays_at_depth_zero() {
            let bus = null_bus();
            let mut parent = core_event("action.start");
            bus.publish(parent.clone());
            for depth in 1..=20 {
                let next = child_of(&parent, "action.start", depth);
                bus.publish(next.clone());
                parent = next;
            }
            let platform = Event::new(EventSource::Twitch, "twitch.chat", serde_json::Value::Null);

            assert_eq!(published_depth(&bus, platform), 0);
        }

        #[test]
        fn held_parent_evicted_from_ring_still_hands_its_depth_to_child() {
            let bus = bus_with_caps(Arc::new(NullEventLogRepo), CHANNEL_CAP, 2);
            let start = child_of(&core_event("twitch.chat"), "action.start", 5);
            let _held = bus.hold_lineage(&start);
            bus.publish(start.clone());
            evict_with_fillers(&bus);
            assert!(bus.lookup(start.id).is_none());

            assert_eq!(
                published_depth(&bus, child_of(&start, "test.loop_event", 0)),
                5
            );
        }

        #[test]
        fn released_hold_leaves_no_depth_behind_for_evicted_parent() {
            let bus = bus_with_caps(Arc::new(NullEventLogRepo), CHANNEL_CAP, 2);
            let start = child_of(&core_event("twitch.chat"), "action.start", 5);
            drop(bus.hold_lineage(&start));
            bus.publish(start.clone());
            evict_with_fillers(&bus);

            assert_eq!(
                published_depth(&bus, child_of(&start, "test.loop_event", 0)),
                0
            );
        }
    }

    fn replayed_root(kind: &str) -> Event {
        let mut root = Event::new(EventSource::Twitch, kind, serde_json::Value::Null);
        root.replay = true;
        root
    }

    mod replay_mark {
        use super::*;

        fn recorded_child_of_replayed_parent() -> Event {
            let bus = null_bus();
            let mut parent = replayed_root("twitch.chat");
            parent.causation_depth = 5;
            bus.publish(parent.clone());
            let due = child_of(&parent, "scheduled.run.due", 0);
            let due_id = due.id;
            bus.record(due);
            bus.lookup(due_id).unwrap()
        }

        #[test]
        fn recorded_child_of_replayed_parent_takes_replay_mark() {
            assert!(recorded_child_of_replayed_parent().replay);
        }

        #[test]
        fn recorded_child_of_replayed_parent_does_not_take_parent_depth() {
            assert_eq!(recorded_child_of_replayed_parent().causation_depth, 0);
        }

        #[test]
        fn held_start_evicted_from_ring_still_hands_replay_mark_to_its_steps() {
            let bus = bus_with_caps(Arc::new(NullEventLogRepo), CHANNEL_CAP, 2);
            let root = replayed_root("twitch.chat");
            let start = child_of(&root, "action.start", 1);
            bus.publish(root.clone());
            let _held = bus.hold_lineage(&start);
            bus.publish(start.clone());
            evict_with_fillers(&bus);
            assert!(bus.lookup(root.id).is_none() && bus.lookup(start.id).is_none());
            let step = child_of(&start, "subaction.run", 0);
            let step_id = step.id;

            bus.publish(step);

            assert!(bus.lookup(step_id).unwrap().replay);
        }
    }

    fn platform_event(source: EventSource) -> Event {
        Event::new(source, "chat.message", serde_json::Value::Null)
    }

    fn origin_after_publish(bus: &EventBus, event: Event) -> DataOrigin {
        let id = event.id;
        bus.publish(event);
        bus.lookup(id).unwrap().data_origin
    }

    mod data_origin {
        use super::*;

        fn kick_rooted_step(bus: &EventBus) -> Event {
            let root = platform_event(EventSource::Kick);
            let start = child_of(&root, "action.start", 1);
            let step = child_of(&start, "subaction.run", 0);
            bus.publish(root);
            bus.publish(start);
            step
        }

        #[test]
        fn published_step_of_platform_rooted_core_chain_carries_that_platform() {
            let bus = null_bus();
            let step = kick_rooted_step(&bus);

            assert_eq!(
                origin_after_publish(&bus, step),
                DataOrigin::Platform(PlatformId::Kick)
            );
        }

        #[test]
        fn recorded_step_of_platform_rooted_core_chain_carries_that_platform() {
            let bus = null_bus();
            let step = kick_rooted_step(&bus);
            let due = child_of(&step, "scheduled.run.due", 0);
            let due_id = due.id;
            bus.publish(step);

            bus.record(due);

            assert_eq!(
                bus.lookup(due_id).unwrap().data_origin,
                DataOrigin::Platform(PlatformId::Kick)
            );
        }

        #[test]
        fn platform_event_caused_by_another_platforms_chain_keeps_its_own_platform() {
            let bus = null_bus();
            let root = platform_event(EventSource::YouTube);
            let start = child_of(&root, "action.start", 1);
            let echo = Event::child_of(
                EventSource::Twitch,
                "chat.message",
                serde_json::Value::Null,
                start.id,
            );
            bus.publish(root);
            bus.publish(start);

            assert_eq!(
                origin_after_publish(&bus, echo),
                DataOrigin::Platform(PlatformId::Twitch)
            );
        }

        #[rstest]
        #[case::uncaused_core(core_event("action.start"), DataOrigin::Local)]
        #[case::unknown_parent(
            child_of(&core_event("lost.parent"), "action.start", 1),
            DataOrigin::Unattributed
        )]
        fn core_event_takes_origin_from_its_lineage(
            #[case] event: Event,
            #[case] expected: DataOrigin,
        ) {
            assert_eq!(origin_after_publish(&null_bus(), event), expected);
        }

        #[test]
        fn origin_of_event_bus_never_saw_is_unattributed() {
            assert_eq!(
                null_bus().data_origin_of(EventId::new()),
                DataOrigin::Unattributed
            );
        }

        #[test]
        fn held_start_evicted_from_ring_still_hands_its_origin_to_its_steps() {
            let bus = bus_with_caps(Arc::new(NullEventLogRepo), CHANNEL_CAP, 2);
            let root = platform_event(EventSource::YouTube);
            let start = child_of(&root, "action.start", 1);
            bus.publish(root.clone());
            let _held = bus.hold_lineage(&start);
            bus.publish(start.clone());
            evict_with_fillers(&bus);
            assert!(bus.lookup(root.id).is_none() && bus.lookup(start.id).is_none());

            assert_eq!(
                origin_after_publish(&bus, child_of(&start, "subaction.run", 0)),
                DataOrigin::Platform(PlatformId::YouTube)
            );
        }
    }

    fn at(unix_nanos: i128) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp_nanos(unix_nanos).unwrap()
    }

    fn stamped(mut event: Event, timestamp: OffsetDateTime) -> Event {
        event.timestamp = timestamp;
        event
    }

    const PUBLISHED_BEFORE: i128 = 1_000_000_000_000_000;

    mod forget_platform {
        use super::*;

        #[rstest]
        #[case::own_platform(EventSource::Twitch, false)]
        #[case::other_platform(EventSource::Kick, true)]
        fn keeps_only_events_not_erased_with_platform(
            #[case] source: EventSource,
            #[case] kept: bool,
        ) {
            let bus = null_bus();
            let event = stamped(platform_event(source), at(PUBLISHED_BEFORE - 1_000_000_000));
            let id = event.id;
            bus.publish(event);

            bus.forget_platform(PlatformId::Twitch, at(PUBLISHED_BEFORE));

            assert_eq!(bus.lookup(id).is_some(), kept);
        }

        #[rstest]
        #[case::just_before_bound(-1, false)]
        #[case::at_bound(0, true)]
        #[case::just_after_bound(1, true)]
        fn keeps_events_published_at_or_after_bound(
            #[case] offset_nanos: i128,
            #[case] kept: bool,
        ) {
            let bus = null_bus();
            let event = stamped(
                platform_event(EventSource::Twitch),
                at(PUBLISHED_BEFORE + offset_nanos),
            );
            let id = event.id;
            bus.publish(event);

            bus.forget_platform(PlatformId::Twitch, at(PUBLISHED_BEFORE));

            assert_eq!(bus.lookup(id).is_some(), kept);
        }
    }

    fn test_marked_root() -> Event {
        Event::new(
            EventSource::Twitch,
            "twitch.chat",
            serde_json::json!({ "test": true }),
        )
    }

    fn live_root() -> Event {
        Event::new(EventSource::Twitch, "twitch.chat", serde_json::Value::Null)
    }

    mod rehearsal {
        use super::*;

        #[rstest]
        #[case::live(live_root(), None)]
        #[case::test_marked(test_marked_root(), Some(RehearsalKind::TestRun))]
        #[case::replayed(replayed_root("twitch.chat"), Some(RehearsalKind::Replay))]
        fn held_child_reports_rehearsal_kind_of_its_root(
            #[case] root: Event,
            #[case] expected: Option<RehearsalKind>,
        ) {
            let bus = null_bus();
            let start = child_of(&root, "action.start", 1);
            let start_id = start.id;
            bus.publish(root);
            let _held = bus.publish_held(start);

            assert_eq!(bus.rehearsal_of(start_id), expected);
        }

        #[rstest]
        #[case::live(live_root(), false)]
        #[case::test_marked(test_marked_root(), true)]
        fn object_payload_child_carries_test_mark_of_its_root(
            #[case] root: Event,
            #[case] expected: bool,
        ) {
            let bus = null_bus();
            let child = Event::child_of(
                EventSource::Core,
                "action.start",
                serde_json::json!({}),
                root.id,
            );
            let child_id = child.id;
            bus.publish(root);

            bus.publish(child);

            assert_eq!(bus.lookup(child_id).unwrap().is_rehearsal(), expected);
        }
    }

    mod data_origin_of {
        use super::*;

        #[test]
        fn returns_platform_of_seen_platform_event() {
            let bus = null_bus();
            let event = platform_event(EventSource::Kick);
            let id = event.id;
            bus.publish(event);

            assert_eq!(
                bus.data_origin_of(id),
                DataOrigin::Platform(PlatformId::Kick)
            );
        }
    }

    mod through_traits {
        use super::*;

        #[test]
        fn publisher_publish_stores_event_in_ring() {
            let bus = null_bus();
            let event = core_event("action.start");
            let id = event.id;

            EventPublisher::publish(&*bus, event);

            assert!(bus.lookup(id).is_some());
        }

        #[tokio::test]
        async fn history_recent_since_returns_published_events() {
            let bus = null_bus();
            let ids = published_ids(&bus, 1);

            let recent = EventHistory::recent_since(&*bus, 10, None).await;

            assert_eq!(ids_of(&recent), ids);
        }

        #[tokio::test]
        async fn history_replay_reports_unknown_event() {
            let bus = null_bus();

            let result = EventHistory::replay_and_publish(&*bus, EventId::new()).await;

            assert!(matches!(result, Err(BusError::EventNotFound(_))));
        }
    }
}
