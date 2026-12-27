use forge_types::RecoverMutex;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

pub(crate) const ANNOUNCEMENT_INTERVAL: Duration = Duration::from_secs(2);
pub(crate) const SHOUTOUT_CHANNEL_INTERVAL: Duration = Duration::from_secs(2 * 60);
pub(crate) const SHOUTOUT_TARGET_INTERVAL: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, PartialEq, Eq, Hash)]
enum CadenceKey {
    ShoutoutChannel,
    ShoutoutTarget(String),
}

#[derive(Default)]
struct AnnouncementState {
    committed: Option<Instant>,
    pending: Vec<Instant>,
}

#[derive(Default)]
pub(crate) struct CadenceLedger {
    last: Mutex<HashMap<CadenceKey, Instant>>,
    announcements: Mutex<AnnouncementState>,
}

pub(crate) struct AnnouncementReservation<'a> {
    ledger: &'a CadenceLedger,
    slot: Instant,
    wait: Duration,
    settled: bool,
}

impl AnnouncementReservation<'_> {
    pub(crate) fn wait(&self) -> Duration {
        self.wait
    }

    pub(crate) fn commit(mut self) {
        self.settled = true;
        let mut state = self.ledger.state();
        state.pending.retain(|slot| *slot != self.slot);
        state.committed = state.committed.max(Some(self.slot));
    }
}

impl Drop for AnnouncementReservation<'_> {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        let mut state = self.ledger.state();
        state.pending.retain(|slot| *slot != self.slot);
    }
}

impl CadenceLedger {
    fn state(&self) -> std::sync::MutexGuard<'_, AnnouncementState> {
        self.announcements.lock_recover()
    }

    pub(crate) fn reserve_announcement(&self) -> AnnouncementReservation<'_> {
        let now = Instant::now();
        let mut state = self.state();
        let slot = state
            .pending
            .iter()
            .copied()
            .chain(state.committed)
            .max()
            .map(|latest| latest + ANNOUNCEMENT_INTERVAL)
            .filter(|next| *next > now)
            .unwrap_or(now);
        state.pending.push(slot);
        AnnouncementReservation {
            ledger: self,
            slot,
            wait: slot.saturating_duration_since(now),
            settled: false,
        }
    }

    pub(crate) fn reserve_shoutout(
        &self,
        target_keys: &[&str],
    ) -> Result<ShoutoutReservation<'_>, Duration> {
        let mut reservation = ShoutoutReservation {
            ledger: self,
            undo: Vec::new(),
            settled: false,
        };
        reservation.extend(target_keys)?;
        Ok(reservation)
    }
}

pub(crate) struct ShoutoutReservation<'a> {
    ledger: &'a CadenceLedger,
    undo: Vec<(CadenceKey, Option<Instant>)>,
    settled: bool,
}

impl ShoutoutReservation<'_> {
    pub(crate) fn extend(&mut self, target_keys: &[&str]) -> Result<(), Duration> {
        let now = Instant::now();
        let mut last = self.ledger.last.lock_recover();
        let held = |key: &CadenceKey| self.undo.iter().any(|(reserved, _)| reserved == key);
        let remaining = |last: &HashMap<CadenceKey, Instant>, key: CadenceKey, interval| {
            if held(&key) {
                return None;
            }
            last.get(&key)
                .and_then(|previous| (*previous + interval).checked_duration_since(now))
                .filter(|remaining| !remaining.is_zero())
        };
        let channel = remaining(
            &last,
            CadenceKey::ShoutoutChannel,
            SHOUTOUT_CHANNEL_INTERVAL,
        );
        let targets = target_keys.iter().filter_map(|key| {
            remaining(
                &last,
                CadenceKey::ShoutoutTarget((*key).to_owned()),
                SHOUTOUT_TARGET_INTERVAL,
            )
        });
        if let Some(blocked) = channel.into_iter().chain(targets).max() {
            return Err(blocked);
        }
        last.retain(|key, at| match key {
            CadenceKey::ShoutoutTarget(..) => at.elapsed() < SHOUTOUT_TARGET_INTERVAL,
            _ => true,
        });
        let keys = std::iter::once(CadenceKey::ShoutoutChannel).chain(
            target_keys
                .iter()
                .map(|key| CadenceKey::ShoutoutTarget((*key).to_owned())),
        );
        let fresh: Vec<CadenceKey> = keys.filter(|key| !held(key)).collect();
        for key in fresh {
            let previous = last.insert(key.clone(), now);
            self.undo.push((key, previous));
        }
        Ok(())
    }

    pub(crate) fn commit(mut self) {
        self.settled = true;
    }
}

impl Drop for ShoutoutReservation<'_> {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        let mut last = self.ledger.last.lock_recover();
        for (key, previous) in self.undo.drain(..).rev() {
            match previous {
                Some(at) => last.insert(key, at),
                None => last.remove(&key),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn record_shoutout(ledger: &CadenceLedger, target_keys: &[&str]) {
        match ledger.reserve_shoutout(target_keys) {
            Ok(reservation) => reservation.commit(),
            Err(remaining) => panic!("expected a free slot, {remaining:?} left"),
        }
    }

    fn shoutout_cooldown(ledger: &CadenceLedger, target_keys: &[&str]) -> Option<Duration> {
        ledger.reserve_shoutout(target_keys).err()
    }

    fn shoutout_reservation<'a>(
        ledger: &'a CadenceLedger,
        target_keys: &[&str],
    ) -> ShoutoutReservation<'a> {
        match ledger.reserve_shoutout(target_keys) {
            Ok(reservation) => reservation,
            Err(remaining) => panic!("expected a free slot, {remaining:?} left"),
        }
    }

    mod announcements {
        use rstest::rstest;

        use super::*;

        #[tokio::test(start_paused = true)]
        async fn committed_sends_are_spaced_by_interval() {
            let ledger = CadenceLedger::default();

            let first = ledger.reserve_announcement();
            let first_wait = first.wait();
            first.commit();
            let second = ledger.reserve_announcement();
            let second_wait = second.wait();
            second.commit();
            tokio::time::advance(SECOND).await;
            let third_wait = ledger.reserve_announcement().wait();

            assert_eq!(
                (first_wait, second_wait, third_wait),
                (
                    Duration::ZERO,
                    ANNOUNCEMENT_INTERVAL,
                    2 * ANNOUNCEMENT_INTERVAL - SECOND
                )
            );
        }

        #[tokio::test(start_paused = true)]
        async fn goes_out_at_once_after_interval() {
            let ledger = CadenceLedger::default();
            ledger.reserve_announcement().commit();

            tokio::time::advance(ANNOUNCEMENT_INTERVAL).await;

            assert_eq!(ledger.reserve_announcement().wait(), Duration::ZERO);
        }

        #[tokio::test(start_paused = true)]
        async fn held_reservation_queues_next_one() {
            let ledger = CadenceLedger::default();
            let _held = ledger.reserve_announcement();

            assert_eq!(ledger.reserve_announcement().wait(), ANNOUNCEMENT_INTERVAL);
        }

        #[rstest]
        #[case::one_dropped_from_empty_queue(false, 1, Duration::ZERO)]
        #[case::two_dropped_from_empty_queue(false, 2, Duration::ZERO)]
        #[case::one_dropped_after_commit(true, 1, ANNOUNCEMENT_INTERVAL)]
        #[case::two_dropped_after_commit(true, 2, ANNOUNCEMENT_INTERVAL)]
        #[tokio::test(start_paused = true)]
        async fn dropped_reservations_return_their_slots(
            #[case] committed_before: bool,
            #[case] dropped: usize,
            #[case] expected: Duration,
        ) {
            let ledger = CadenceLedger::default();
            if committed_before {
                ledger.reserve_announcement().commit();
            }
            let held: Vec<_> = (0..dropped)
                .map(|_| ledger.reserve_announcement())
                .collect();

            drop(held);

            assert_eq!(ledger.reserve_announcement().wait(), expected);
        }

        #[tokio::test(start_paused = true)]
        async fn dropping_earlier_keeps_later_wait() {
            let ledger = CadenceLedger::default();
            ledger.reserve_announcement().commit();
            let earlier = ledger.reserve_announcement();
            let later = ledger.reserve_announcement();

            drop(earlier);

            assert_eq!(later.wait(), 2 * ANNOUNCEMENT_INTERVAL);
        }

        #[rstest]
        #[case::later_held(false)]
        #[case::later_committed(true)]
        #[tokio::test(start_paused = true)]
        async fn dropping_earlier_keeps_later_slot(#[case] commit_later: bool) {
            let ledger = CadenceLedger::default();
            ledger.reserve_announcement().commit();
            let earlier = ledger.reserve_announcement();
            let later = ledger.reserve_announcement();
            drop(earlier);
            let _held = if commit_later {
                later.commit();
                None
            } else {
                Some(later)
            };

            assert_eq!(
                ledger.reserve_announcement().wait(),
                3 * ANNOUNCEMENT_INTERVAL
            );
        }
    }

    mod shoutouts {
        use rstest::rstest;

        use super::*;

        #[tokio::test(start_paused = true)]
        async fn channel_cooldown_blocks_other_targets() {
            let ledger = CadenceLedger::default();
            record_shoutout(&ledger, &["id:1"]);

            let at_start = shoutout_cooldown(&ledger, &["id:2"]);
            tokio::time::advance(SHOUTOUT_CHANNEL_INTERVAL - SECOND).await;
            let one_second_left = shoutout_cooldown(&ledger, &["id:2"]);

            assert_eq!(
                (at_start, one_second_left),
                (Some(SHOUTOUT_CHANNEL_INTERVAL), Some(SECOND))
            );
        }

        #[tokio::test(start_paused = true)]
        async fn target_cooldown_blocks_same_target() {
            let ledger = CadenceLedger::default();
            record_shoutout(&ledger, &["id:1"]);
            tokio::time::advance(SHOUTOUT_CHANNEL_INTERVAL + SECOND).await;

            assert_eq!(
                shoutout_cooldown(&ledger, &["id:1"]),
                Some(SHOUTOUT_TARGET_INTERVAL - SHOUTOUT_CHANNEL_INTERVAL - SECOND)
            );
        }

        #[rstest]
        #[case::channel(SHOUTOUT_CHANNEL_INTERVAL, "id:2")]
        #[case::target(SHOUTOUT_TARGET_INTERVAL, "id:1")]
        #[tokio::test(start_paused = true)]
        async fn cooldown_ends_exactly_at_window(#[case] window: Duration, #[case] key: &str) {
            let ledger = CadenceLedger::default();
            record_shoutout(&ledger, &["id:1"]);

            tokio::time::advance(window).await;

            assert_eq!(shoutout_cooldown(&ledger, &[key]), None);
        }

        #[rstest]
        #[case::login("login:target")]
        #[case::id("id:555")]
        #[tokio::test(start_paused = true)]
        async fn any_recorded_key_blocks_target(#[case] key: &str) {
            let ledger = CadenceLedger::default();
            record_shoutout(&ledger, &["login:target", "id:555"]);
            tokio::time::advance(SHOUTOUT_CHANNEL_INTERVAL + SECOND).await;

            assert!(shoutout_cooldown(&ledger, &[key]).is_some());
        }

        #[tokio::test(start_paused = true)]
        async fn unrelated_target_is_free_after_channel_window() {
            let ledger = CadenceLedger::default();
            record_shoutout(&ledger, &["login:target", "id:555"]);
            tokio::time::advance(SHOUTOUT_CHANNEL_INTERVAL + SECOND).await;

            assert_eq!(shoutout_cooldown(&ledger, &["id:777", "login:other"]), None);
        }

        #[tokio::test(start_paused = true)]
        async fn held_reservation_blocks_concurrent_shoutout() {
            let ledger = CadenceLedger::default();
            let _held = shoutout_reservation(&ledger, &["id:1"]);

            assert_eq!(
                shoutout_cooldown(&ledger, &["id:2"]),
                Some(SHOUTOUT_CHANNEL_INTERVAL)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn dropped_reservation_releases_every_key_it_took() {
            let ledger = CadenceLedger::default();
            let mut reservation = shoutout_reservation(&ledger, &["login:target"]);
            assert_eq!(reservation.extend(&["id:555"]), Ok(()));

            drop(reservation);

            assert_eq!(
                shoutout_cooldown(&ledger, &["login:target", "id:555"]),
                None
            );
        }

        #[tokio::test(start_paused = true)]
        async fn refused_extension_reports_target_cooldown() {
            let ledger = CadenceLedger::default();
            record_shoutout(&ledger, &["id:1"]);
            tokio::time::advance(SHOUTOUT_CHANNEL_INTERVAL).await;
            let mut reservation = shoutout_reservation(&ledger, &["login:alias"]);

            assert_eq!(
                reservation.extend(&["id:1"]),
                Err(SHOUTOUT_TARGET_INTERVAL - SHOUTOUT_CHANNEL_INTERVAL)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn refused_extension_releases_channel_on_drop() {
            let ledger = CadenceLedger::default();
            record_shoutout(&ledger, &["id:1"]);
            tokio::time::advance(SHOUTOUT_CHANNEL_INTERVAL).await;
            let mut reservation = shoutout_reservation(&ledger, &["login:alias"]);
            let _refused = reservation.extend(&["id:1"]);

            drop(reservation);

            assert_eq!(shoutout_cooldown(&ledger, &["id:2"]), None);
        }
    }
}
