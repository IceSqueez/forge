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

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_secs(60);
    const TICK: Duration = Duration::from_secs(1);

    struct ManualClock(std::sync::Mutex<Instant>);

    impl ManualClock {
        fn started() -> Arc<Self> {
            Arc::new(Self(std::sync::Mutex::new(Instant::now())))
        }

        fn advance(&self, by: Duration) {
            *self.0.lock().unwrap() += by;
        }
    }

    impl MonotonicClock for ManualClock {
        fn now(&self) -> Instant {
            *self.0.lock().unwrap()
        }

        fn sleep(&self, duration: Duration) {
            self.advance(duration);
        }
    }

    fn map_on_manual_clock(capacity: usize) -> (CooldownMap, Arc<ManualClock>) {
        let clock = ManualClock::started();
        (CooldownMap::on_clock(capacity, clock.clone()), clock)
    }

    fn user_key(instance: TriggerInstanceId, user: &str) -> CooldownKey {
        (instance, Some(user.to_owned()))
    }

    mod remaining_or_stamp {
        use super::*;

        #[test]
        fn passes_unstamped_key() {
            let mut map = CooldownMap::new(16);

            let remaining = map.remaining_or_stamp(
                user_key(TriggerInstanceId::new(), "alice"),
                WINDOW,
                EventId::new(),
            );

            assert!(remaining.is_none());
        }

        #[test]
        fn reports_remaining_time_inside_window() {
            let (mut map, clock) = map_on_manual_clock(16);
            let key = user_key(TriggerInstanceId::new(), "alice");
            map.remaining_or_stamp(key.clone(), WINDOW, EventId::new());

            clock.advance(TICK);

            assert_eq!(
                map.remaining_or_stamp(key, WINDOW, EventId::new()),
                Some(WINDOW - TICK)
            );
        }

        #[test]
        fn holds_window_on_its_last_tick() {
            let (mut map, clock) = map_on_manual_clock(16);
            let key = user_key(TriggerInstanceId::new(), "alice");
            map.remaining_or_stamp(key.clone(), WINDOW, EventId::new());

            clock.advance(WINDOW - TICK);

            assert_eq!(
                map.remaining_or_stamp(key, WINDOW, EventId::new()),
                Some(TICK)
            );
        }

        #[test]
        fn reopens_window_exactly_at_its_end() {
            let (mut map, clock) = map_on_manual_clock(16);
            let key = user_key(TriggerInstanceId::new(), "alice");
            map.remaining_or_stamp(key.clone(), WINDOW, EventId::new());

            clock.advance(WINDOW);

            assert_eq!(map.remaining_or_stamp(key, WINDOW, EventId::new()), None);
        }

        #[test]
        fn stamping_event_does_not_throttle_itself() {
            let mut map = CooldownMap::new(16);
            let key = user_key(TriggerInstanceId::new(), "alice");
            let event = EventId::new();
            map.remaining_or_stamp(key.clone(), WINDOW, event);

            assert!(map.remaining_or_stamp(key, WINDOW, event).is_none());
        }

        #[test]
        fn prunes_expired_entry_before_capacity_is_reached() {
            let (mut map, clock) = map_on_manual_clock(1024);
            let instance = TriggerInstanceId::new();
            map.remaining_or_stamp(user_key(instance, "gone"), WINDOW, EventId::new());
            clock.advance(WINDOW);

            map.remaining_or_stamp(user_key(instance, "live"), WINDOW, EventId::new());

            assert_eq!(map.entries.len(), 1);
        }

        mod at_capacity {
            use super::*;

            fn map_past_capacity() -> (CooldownMap, CooldownKey, CooldownKey) {
                let (mut map, clock) = map_on_manual_clock(2);
                let instance = TriggerInstanceId::new();
                let (first, second) = (user_key(instance, "first"), user_key(instance, "second"));
                for key in [first.clone(), second.clone(), user_key(instance, "third")] {
                    map.remaining_or_stamp(key, WINDOW, EventId::new());
                    clock.advance(TICK);
                }
                (map, first, second)
            }

            #[test]
            fn keeps_throttling_surviving_key() {
                let (mut map, _, second) = map_past_capacity();

                assert!(
                    map.remaining_or_stamp(second, WINDOW, EventId::new())
                        .is_some()
                );
            }

            #[test]
            fn fails_open_for_evicted_oldest_key() {
                let (mut map, first, _) = map_past_capacity();

                assert!(
                    map.remaining_or_stamp(first, WINDOW, EventId::new())
                        .is_none()
                );
            }
        }
    }

    mod release {
        use super::*;

        #[test]
        fn reopens_window_for_stamping_event() {
            let mut map = CooldownMap::new(16);
            let key = user_key(TriggerInstanceId::new(), "alice");
            let stamping = EventId::new();
            map.remaining_or_stamp(key.clone(), WINDOW, stamping);

            map.release(&key, stamping);

            assert!(
                map.remaining_or_stamp(key, WINDOW, EventId::new())
                    .is_none()
            );
        }

        #[test]
        fn keeps_window_spent_for_foreign_event() {
            let mut map = CooldownMap::new(16);
            let key = user_key(TriggerInstanceId::new(), "alice");
            map.remaining_or_stamp(key.clone(), WINDOW, EventId::new());

            map.release(&key, EventId::new());

            assert!(
                map.remaining_or_stamp(key, WINDOW, EventId::new())
                    .is_some()
            );
        }

        #[test]
        fn leaves_other_users_window_spent() {
            let mut map = CooldownMap::new(16);
            let instance = TriggerInstanceId::new();
            let event = EventId::new();
            let (alice, bob) = (user_key(instance, "alice"), user_key(instance, "bob"));
            map.remaining_or_stamp(alice.clone(), WINDOW, event);
            map.remaining_or_stamp(bob.clone(), WINDOW, event);

            map.release(&alice, event);

            assert!(
                map.remaining_or_stamp(bob, WINDOW, EventId::new())
                    .is_some()
            );
        }
    }
}
