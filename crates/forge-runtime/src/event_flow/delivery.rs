use std::sync::Arc;

use arc_swap::ArcSwap;
use forge_events::{
    ActionDone, ActionSkipped, ActionStarted, CommandMatched, DeliveryLane, Event, EventSource,
    SubActionDone, SubActionRun, TRIGGER_BLOCKED_KIND, TypedEvent,
};
use forge_registry::{TriggerRegistry, kind_matches_prefix};
use tokio::sync::mpsc::{self, error::TrySendError};

use crate::event_flow::delivery_loss::ConsumerLossCounters;
use crate::event_flow::event_ring::EventRing;

const RECOVERY_HEADROOM_DIVISOR: usize = 2;

pub const TRIGGER_EVALUATOR: &str = "trigger_evaluator";
pub const EVENT_LOG: &str = "event_log";
pub const CHAT_HISTORY: &str = "chat_history";
pub const VIEWER_TRACKER: &str = "viewer_tracker";
pub const LATEST_VALUES: &str = "latest_values";
pub const LATEST_OVERLAYS: &str = "latest_overlays";
pub(crate) const CHAT_OVERLAYS: &str = "chat_overlays";
pub const RUN_HISTORY: &str = "run_history";
pub const EVENT_TRAIL: &str = "event_trail";
pub(crate) const TIMER_SCHEDULER: &str = "timer_scheduler";
pub(crate) const NOTIFICATION_POLICY: &str = "notification_policy";
pub(crate) const TWITCH_EMOTE_LEXICON: &str = "twitch_emote_lexicon";
pub const FOLLOW_KNOWLEDGE: &str = "follow_knowledge";
pub const UNNAMED_OBSERVER: &str = "observer";

const CORE_BULK_KINDS: &[&str] = &[
    ActionStarted::KIND,
    ActionDone::KIND,
    ActionSkipped::KIND,
    SubActionRun::KIND,
    SubActionDone::KIND,
    CommandMatched::KIND,
    TRIGGER_BLOCKED_KIND,
];

const LINEAGE_WALK_CEILING: usize = 64;

struct BulkRule {
    source: Option<EventSource>,
    kind_prefix: Option<String>,
}

#[derive(Default)]
pub(crate) struct LaneTable {
    declared: Vec<BulkRule>,
}

impl LaneTable {
    pub(crate) fn from_registry(registry: &TriggerRegistry) -> Self {
        let declared = registry
            .all()
            .filter(|descriptor| descriptor.delivery_lane() == DeliveryLane::Bulk)
            .map(|descriptor| {
                let filter = descriptor.event_filter();
                BulkRule {
                    source: filter.source,
                    kind_prefix: filter.kind_prefix,
                }
            })
            .collect();
        Self { declared }
    }

    pub(crate) fn lane_of(&self, event: &Event) -> DeliveryLane {
        if is_run_telemetry(event) {
            return DeliveryLane::Bulk;
        }
        let declared_bulk = self.declared.iter().any(|rule| {
            rule.source.is_none_or(|source| source == event.source)
                && rule
                    .kind_prefix
                    .as_deref()
                    .is_none_or(|prefix| kind_matches_prefix(&event.kind, prefix))
        });
        if declared_bulk {
            DeliveryLane::Bulk
        } else {
            DeliveryLane::Priority
        }
    }

    pub(crate) fn is_transient(&self, event: &Event, ring: &EventRing) -> bool {
        if !is_run_telemetry(event) {
            return false;
        }
        let mut cursor = event.caused_by;
        for _ in 0..LINEAGE_WALK_CEILING {
            let Some(parent) = cursor.and_then(|id| ring.get(id)) else {
                return false;
            };
            match parent.caused_by {
                Some(next) => cursor = Some(next),
                None => {
                    return parent.source != EventSource::Core
                        && self.lane_of(parent) == DeliveryLane::Bulk;
                }
            }
        }
        false
    }
}

fn is_run_telemetry(event: &Event) -> bool {
    event.source == EventSource::Core && CORE_BULK_KINDS.contains(&event.kind.as_str())
}

pub(crate) struct CriticalSink {
    priority: mpsc::Sender<Arc<Event>>,
    bulk: mpsc::Sender<Arc<Event>>,
    loss: Arc<ConsumerLossCounters>,
    durable_only: bool,
}

impl CriticalSink {
    pub(crate) fn open(
        priority_capacity: usize,
        bulk_capacity: usize,
        loss: Arc<ConsumerLossCounters>,
    ) -> (Self, CriticalSubscription) {
        let (priority_tx, priority_rx) = mpsc::channel(priority_capacity.max(1));
        let (bulk_tx, bulk_rx) = mpsc::channel(bulk_capacity.max(1));
        (
            Self {
                priority: priority_tx,
                bulk: bulk_tx,
                loss,
                durable_only: false,
            },
            CriticalSubscription {
                priority: priority_rx,
                bulk: bulk_rx,
            },
        )
    }

    pub(crate) fn durable_only(mut self) -> Self {
        self.durable_only = true;
        self
    }

    pub(crate) fn offer(&self, event: &Arc<Event>, lane: DeliveryLane) -> Offered {
        let sender = match lane {
            DeliveryLane::Priority => &self.priority,
            DeliveryLane::Bulk => &self.bulk,
        };
        match sender.try_send(Arc::clone(event)) {
            Ok(()) => {
                if self.loss.is_overflowing(lane)
                    && sender.capacity() >= sender.max_capacity() / RECOVERY_HEADROOM_DIVISOR
                {
                    self.loss.lane_recovered(lane);
                }
                Offered::Queued
            }
            Err(TrySendError::Full(_)) => {
                self.loss.lane_dropped(lane);
                Offered::Dropped
            }
            Err(TrySendError::Closed(_)) => Offered::Closed,
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.priority.is_closed()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Offered {
    Queued,
    Dropped,
    Closed,
}

pub(crate) struct CriticalSinks(ArcSwap<Vec<Arc<CriticalSink>>>);

impl CriticalSinks {
    pub(crate) fn new() -> Self {
        Self(ArcSwap::from_pointee(Vec::new()))
    }

    pub(crate) fn add(&self, sink: CriticalSink) {
        let sink = Arc::new(sink);
        self.0.rcu(|sinks| {
            let mut next: Vec<Arc<CriticalSink>> = sinks
                .iter()
                .filter(|existing| !existing.is_closed())
                .cloned()
                .collect();
            next.push(Arc::clone(&sink));
            next
        });
    }

    pub(crate) fn deliver(&self, event: &Arc<Event>, lane: DeliveryLane, transient: bool) {
        let sinks = self.0.load();
        let mut any_closed = false;
        for sink in sinks.iter() {
            if transient && sink.durable_only {
                any_closed |= sink.is_closed();
                continue;
            }
            any_closed |= sink.offer(event, lane) == Offered::Closed;
        }
        if any_closed {
            self.0.rcu(|sinks| {
                sinks
                    .iter()
                    .filter(|sink| !sink.is_closed())
                    .cloned()
                    .collect::<Vec<_>>()
            });
        }
    }
}

pub(crate) struct CriticalSubscription {
    priority: mpsc::Receiver<Arc<Event>>,
    bulk: mpsc::Receiver<Arc<Event>>,
}

impl CriticalSubscription {
    pub(crate) async fn recv(&mut self) -> Option<Arc<Event>> {
        tokio::select! {
            biased;
            Some(event) = self.priority.recv() => Some(event),
            Some(event) = self.bulk.recv() => Some(event),
            else => None,
        }
    }

    pub(crate) fn try_recv(&mut self) -> Option<Arc<Event>> {
        self.priority
            .try_recv()
            .ok()
            .or_else(|| self.bulk.try_recv().ok())
    }
}
