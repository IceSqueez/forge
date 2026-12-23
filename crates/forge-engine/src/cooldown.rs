use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_types::{EventId, MonotonicClock, SystemMonotonicClock, TriggerInstanceId};

pub(crate) type CooldownKey = (TriggerInstanceId, Option<String>);

struct CooldownEntry {
    stamped_at: Instant,
    window: Duration,
    event_id: EventId,
}

impl CooldownEntry {
    fn is_expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.stamped_at) >= self.window
    }
}

pub(crate) struct CooldownMap {
    entries: HashMap<CooldownKey, CooldownEntry>,
    capacity: usize,
    clock: Arc<dyn MonotonicClock + Send + Sync>,
}

impl CooldownMap {
    pub(crate) fn new(capacity: usize) -> Self {
        Self::on_clock(capacity, Arc::new(SystemMonotonicClock))
    }

    fn on_clock(capacity: usize, clock: Arc<dyn MonotonicClock + Send + Sync>) -> Self {
        Self {
            entries: HashMap::new(),
            capacity: capacity.max(1),
            clock,
        }
    }

    pub(crate) fn remaining_or_stamp(
        &mut self,
        key: CooldownKey,
        window: Duration,
        event_id: EventId,
    ) -> Option<Duration> {
        let now = self.clock.now();
        if let Some(entry) = self.entries.get(&key) {
            if entry.event_id == event_id {
                return None;
            }
            let elapsed = now.saturating_duration_since(entry.stamped_at);
            if elapsed < window {
                return Some(window - elapsed);
            }
        }

        self.entries.retain(|_, entry| !entry.is_expired(now));

        if self.entries.len() >= self.capacity && !self.entries.contains_key(&key) {
            self.evict_oldest();
        }

        self.entries.insert(
            key,
            CooldownEntry {
                stamped_at: now,
                window,
                event_id,
            },
        );
        None
    }

    pub(crate) fn release(&mut self, key: &CooldownKey, event_id: EventId) {
        if self
            .entries
            .get(key)
            .is_some_and(|entry| entry.event_id == event_id)
        {
            self.entries.remove(key);
        }
    }

    fn evict_oldest(&mut self) {
        let oldest = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.stamped_at)
            .map(|(key, _)| key.clone());

        if let Some(key) = oldest {
            self.entries.remove(&key);
        }
    }
}
