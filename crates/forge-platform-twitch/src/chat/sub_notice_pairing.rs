use std::collections::VecDeque;
use tokio::time::{Duration, Instant};

const SUB_NOTICE_WAIT: Duration = Duration::from_secs(2);
const UNCLAIMED_NOTICE_MAX_AGE: Duration = Duration::from_secs(2);
const WAITING_SUB_LIMIT: usize = 64;
const UNCLAIMED_NOTICE_LIMIT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SubNoticeKind {
    Sub,
    Resub,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SubNoticeKey {
    kind: SubNoticeKind,
    chatter_id: String,
}

impl SubNoticeKey {
    pub(super) fn new(kind: SubNoticeKind, chatter_id: impl Into<String>) -> Self {
        Self {
            kind,
            chatter_id: chatter_id.into(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ReleasedSub<T> {
    pub(super) held: T,
    pub(super) is_prime: bool,
}

impl<T> ReleasedSub<T> {
    pub(super) fn without_notice(held: T) -> Self {
        Self {
            held,
            is_prime: false,
        }
    }
}

struct WaitingSub<T> {
    key: SubNoticeKey,
    deadline: Instant,
    held: T,
}

struct UnclaimedNotice {
    key: SubNoticeKey,
    is_prime: bool,
    received_at: Instant,
}

pub(super) struct SubNoticePairing<T> {
    waiting: VecDeque<WaitingSub<T>>,
    unclaimed: VecDeque<UnclaimedNotice>,
}

impl<T> Default for SubNoticePairing<T> {
    fn default() -> Self {
        Self {
            waiting: VecDeque::new(),
            unclaimed: VecDeque::new(),
        }
    }
}

impl<T> SubNoticePairing<T> {
    pub(super) fn take_notice(&mut self, key: &SubNoticeKey, now: Instant) -> Option<bool> {
        self.forget_stale_notices(now);
        let index = self
            .unclaimed
            .iter()
            .position(|notice| notice.key == *key)?;
        self.unclaimed.remove(index).map(|notice| notice.is_prime)
    }

    pub(super) fn wait_evicting_oldest(
        &mut self,
        key: SubNoticeKey,
        held: T,
        now: Instant,
    ) -> Option<ReleasedSub<T>> {
        let evicted = if self.waiting.len() >= WAITING_SUB_LIMIT {
            self.waiting.pop_front().map(WaitingSub::without_notice)
        } else {
            None
        };
        self.waiting.push_back(WaitingSub {
            key,
            deadline: now + SUB_NOTICE_WAIT,
            held,
        });
        evicted
    }

    pub(super) fn offer_notice(
        &mut self,
        key: SubNoticeKey,
        is_prime: bool,
        now: Instant,
    ) -> Option<ReleasedSub<T>> {
        if let Some(index) = self.waiting.iter().position(|waiting| waiting.key == key) {
            return self.waiting.remove(index).map(|waiting| ReleasedSub {
                held: waiting.held,
                is_prime,
            });
        }
        self.forget_stale_notices(now);
        if self.unclaimed.len() >= UNCLAIMED_NOTICE_LIMIT {
            self.unclaimed.pop_front();
        }
        self.unclaimed.push_back(UnclaimedNotice {
            key,
            is_prime,
            received_at: now,
        });
        None
    }

    pub(super) fn release_expired(&mut self, now: Instant) -> Vec<ReleasedSub<T>> {
        let mut released = Vec::new();
        while let Some(waiting) = self.waiting.pop_front_if(|waiting| waiting.deadline <= now) {
            released.push(waiting.without_notice());
        }
        released
    }

    pub(super) fn release_all(&mut self) -> Vec<ReleasedSub<T>> {
        self.waiting
            .drain(..)
            .map(WaitingSub::without_notice)
            .collect()
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.waiting.front().map(|waiting| waiting.deadline)
    }

    fn forget_stale_notices(&mut self, now: Instant) {
        self.unclaimed.retain(|notice| {
            now.saturating_duration_since(notice.received_at) <= UNCLAIMED_NOTICE_MAX_AGE
        });
    }
}

impl<T> WaitingSub<T> {
    fn without_notice(self) -> ReleasedSub<T> {
        ReleasedSub::without_notice(self.held)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const NANOSECOND: Duration = Duration::from_nanos(1);

    fn sub_of(user: &str) -> SubNoticeKey {
        SubNoticeKey::new(SubNoticeKind::Sub, user)
    }

    fn resub_of(user: &str) -> SubNoticeKey {
        SubNoticeKey::new(SubNoticeKind::Resub, user)
    }

    fn released(held: &'static str, is_prime: bool) -> ReleasedSub<&'static str> {
        ReleasedSub { held, is_prime }
    }

    mod offer_notice {
        use super::*;

        #[rstest]
        #[case::prime(true)]
        #[case::plain(false)]
        fn releases_waiting_sub_with_notice_prime_flag(#[case] is_prime: bool) {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(sub_of("1"), "sub", start);

            let paired =
                pairing.offer_notice(sub_of("1"), is_prime, start + Duration::from_secs(1));

            assert_eq!(paired, Some(released("sub", is_prime)));
        }

        #[rstest]
        #[case::sub_waits_resub_notice(sub_of("1"), resub_of("1"))]
        #[case::resub_waits_sub_notice(resub_of("1"), sub_of("1"))]
        fn ignores_other_sub_kind_of_same_user(
            #[case] waiting: SubNoticeKey,
            #[case] notice: SubNoticeKey,
        ) {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(waiting, "held", start);

            assert_eq!(pairing.offer_notice(notice, true, start), None);
        }

        #[test]
        fn forgets_oldest_notice_over_unclaimed_limit() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::<&str>::default();
            for user in 0..=UNCLAIMED_NOTICE_LIMIT {
                pairing.offer_notice(sub_of(&user.to_string()), true, start);
            }

            assert_eq!(
                (
                    pairing.take_notice(&sub_of("0"), start),
                    pairing.take_notice(&sub_of("1"), start)
                ),
                (None, Some(true))
            );
        }
    }

    mod take_notice {
        use super::*;

        #[test]
        fn claims_notice_buffered_before_sub() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::<&str>::default();
            pairing.offer_notice(sub_of("1"), true, start);

            assert_eq!(
                pairing.take_notice(&sub_of("1"), start + Duration::from_secs(1)),
                Some(true)
            );
        }

        #[test]
        fn claims_notice_only_once() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::<&str>::default();
            pairing.offer_notice(sub_of("1"), true, start);
            pairing.take_notice(&sub_of("1"), start);

            assert_eq!(pairing.take_notice(&sub_of("1"), start), None);
        }

        #[rstest]
        #[case::sub_notice_resub_claimant(sub_of("1"), resub_of("1"))]
        #[case::resub_notice_sub_claimant(resub_of("1"), sub_of("1"))]
        fn ignores_other_sub_kind_of_same_user(
            #[case] notice: SubNoticeKey,
            #[case] claimant: SubNoticeKey,
        ) {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::<&str>::default();
            pairing.offer_notice(notice, true, start);

            assert_eq!(pairing.take_notice(&claimant, start), None);
        }

        #[rstest]
        #[case::at_max_age_pairs(UNCLAIMED_NOTICE_MAX_AGE, Some(true))]
        #[case::past_max_age_misses(UNCLAIMED_NOTICE_MAX_AGE + NANOSECOND, None)]
        fn pairs_only_within_max_age(#[case] age: Duration, #[case] expected: Option<bool>) {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::<&str>::default();
            pairing.offer_notice(sub_of("1"), true, start);

            assert_eq!(pairing.take_notice(&sub_of("1"), start + age), expected);
        }
    }

    mod wait_evicting_oldest {
        use super::*;

        #[rstest]
        #[case::at_limit_evicts_nothing(WAITING_SUB_LIMIT - 1, None)]
        #[case::over_limit_releases_oldest_plain(
            WAITING_SUB_LIMIT,
            Some(ReleasedSub { held: 0, is_prime: false })
        )]
        fn evicts_only_over_waiting_limit(
            #[case] already_waiting: usize,
            #[case] expected: Option<ReleasedSub<usize>>,
        ) {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            for user in 0..already_waiting {
                pairing.wait_evicting_oldest(sub_of(&user.to_string()), user, start);
            }

            assert_eq!(
                pairing.wait_evicting_oldest(sub_of("last"), already_waiting, start),
                expected
            );
        }
    }

    mod release_expired {
        use super::*;

        #[rstest]
        #[case::one_nanosecond_before_wait_end(SUB_NOTICE_WAIT - NANOSECOND, Vec::new())]
        #[case::at_wait_end_releases_plain(SUB_NOTICE_WAIT, vec![released("sub", false)])]
        fn releases_waiting_sub_from_wait_end(
            #[case] elapsed: Duration,
            #[case] expected: Vec<ReleasedSub<&'static str>>,
        ) {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(sub_of("1"), "sub", start);

            assert_eq!(pairing.release_expired(start + elapsed), expected);
        }

        #[test]
        fn releases_only_subs_whose_wait_ended() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(sub_of("1"), "first", start);
            pairing.wait_evicting_oldest(sub_of("2"), "second", start + Duration::from_secs(1));

            assert_eq!(
                pairing.release_expired(start + SUB_NOTICE_WAIT),
                vec![released("first", false)]
            );
        }
    }

    mod next_deadline {
        use super::*;

        #[test]
        fn is_none_without_waiting_sub() {
            assert_eq!(SubNoticePairing::<&str>::default().next_deadline(), None);
        }

        #[test]
        fn is_oldest_waiting_sub_wait_end() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(sub_of("1"), "first", start);
            pairing.wait_evicting_oldest(sub_of("2"), "second", start + Duration::from_secs(1));

            assert_eq!(pairing.next_deadline(), Some(start + SUB_NOTICE_WAIT));
        }
    }

    mod release_all {
        use super::*;

        #[test]
        fn flushes_every_waiting_sub_plain_in_arrival_order() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(sub_of("1"), "first", start);
            pairing.wait_evicting_oldest(resub_of("2"), "second", start);

            assert_eq!(
                pairing.release_all(),
                vec![released("first", false), released("second", false)]
            );
        }
    }

    mod released_sub {
        use super::*;

        #[test]
        fn paired_sub_is_never_released_by_expiry_or_flush() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(sub_of("1"), "paired", start);
            pairing.offer_notice(sub_of("1"), true, start);

            assert_eq!(
                (
                    pairing.release_expired(start + SUB_NOTICE_WAIT),
                    pairing.release_all()
                ),
                (Vec::new(), Vec::new())
            );
        }

        #[test]
        fn expired_sub_is_never_released_by_flush() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(sub_of("1"), "expired", start);
            pairing.release_expired(start + SUB_NOTICE_WAIT);

            assert_eq!(pairing.release_all(), Vec::new());
        }

        #[test]
        fn flushed_sub_is_never_released_by_expiry() {
            let start = Instant::now();
            let mut pairing = SubNoticePairing::default();
            pairing.wait_evicting_oldest(sub_of("1"), "flushed", start);
            pairing.release_all();

            assert_eq!(pairing.release_expired(start + SUB_NOTICE_WAIT), Vec::new());
        }
    }
}
