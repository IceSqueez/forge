use std::time::{Duration, Instant};

use forge_net::{Cooldown, MAX_REMOTE_COOLDOWN};
use rstest::rstest;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn cooled(now: Instant, retry_after: Duration) -> Cooldown {
    let mut cooldown = Cooldown::default();
    cooldown.extend(now, retry_after);
    cooldown
}

fn latest_reachable_instant() -> Instant {
    let mut instant = Instant::now();
    let mut step = Duration::from_secs(u64::MAX >> 1);
    while step >= Duration::from_secs(1) {
        match instant.checked_add(step) {
            Some(later) => instant = later,
            None => step /= 2,
        }
    }
    instant
}

mod extend {
    use super::*;

    fn remaining_after_second_hint(
        first: Duration,
        offset: Duration,
        second: Duration,
    ) -> Duration {
        let t0 = Instant::now();
        let mut cooldown = cooled(t0, first);
        let later = t0 + offset;
        cooldown.extend(later, second);
        cooldown.remaining(later)
    }

    #[rstest]
    #[case::shorter_hint_same_instant(secs(30), secs(0), secs(5), secs(30))]
    #[case::shorter_hint_later(secs(30), secs(10), secs(5), secs(20))]
    #[case::equal_deadline_later(secs(30), secs(10), secs(20), secs(20))]
    #[case::zero_hint_after_cooldown(secs(30), secs(1), secs(0), secs(29))]
    fn keeps_later_existing_deadline(
        #[case] first: Duration,
        #[case] offset: Duration,
        #[case] second: Duration,
        #[case] expected_left: Duration,
    ) {
        assert_eq!(
            remaining_after_second_hint(first, offset, second),
            expected_left
        );
    }

    #[rstest]
    #[case::longer_hint_same_instant(secs(5), secs(0), secs(30), secs(30))]
    #[case::longer_deadline_later(secs(30), secs(10), secs(25), secs(25))]
    fn moves_to_longer_deadline(
        #[case] first: Duration,
        #[case] offset: Duration,
        #[case] second: Duration,
        #[case] expected_left: Duration,
    ) {
        assert_eq!(
            remaining_after_second_hint(first, offset, second),
            expected_left
        );
    }

    #[rstest]
    #[case::below_ceiling(MAX_REMOTE_COOLDOWN - secs(1))]
    #[case::at_ceiling(MAX_REMOTE_COOLDOWN)]
    #[case::above_ceiling(MAX_REMOTE_COOLDOWN + secs(1))]
    #[case::duration_max(Duration::MAX)]
    fn clamps_hint_to_ceiling(#[case] hint: Duration) {
        let t0 = Instant::now();
        assert_eq!(
            cooled(t0, hint).remaining(t0),
            hint.min(MAX_REMOTE_COOLDOWN)
        );
    }

    #[test]
    fn clamped_hint_keeps_longer_existing_deadline() {
        let t0 = Instant::now();
        let mut cooldown = cooled(t0, MAX_REMOTE_COOLDOWN);
        let later = t0 + secs(600);
        cooldown.extend(later, Duration::MAX);
        assert_eq!(cooldown.remaining(later), MAX_REMOTE_COOLDOWN);
    }

    #[test]
    fn ignores_overflowing_deadline_when_fresh() {
        let edge = latest_reachable_instant();
        assert_eq!(
            cooled(edge, MAX_REMOTE_COOLDOWN).remaining(edge),
            Duration::ZERO
        );
    }

    #[test]
    fn keeps_existing_deadline_when_new_one_overflows() {
        let edge = latest_reachable_instant();
        let before = edge
            .checked_sub(secs(60))
            .expect("an instant past now has room one minute back");
        let mut cooldown = cooled(before, secs(30));
        cooldown.extend(edge, MAX_REMOTE_COOLDOWN);
        assert_eq!(cooldown.remaining(before), secs(30));
    }
}

mod remaining {
    use super::*;

    #[test]
    fn is_zero_when_untouched() {
        assert_eq!(
            Cooldown::default().remaining(Instant::now()),
            Duration::ZERO
        );
    }

    #[rstest]
    #[case::start(Duration::ZERO, secs(5))]
    #[case::mid(secs(4), secs(1))]
    #[case::last_millisecond(secs(5) - Duration::from_millis(1), Duration::from_millis(1))]
    fn counts_down(#[case] elapsed: Duration, #[case] expected: Duration) {
        let t0 = Instant::now();
        assert_eq!(cooled(t0, secs(5)).remaining(t0 + elapsed), expected);
    }

    #[rstest]
    #[case::at_deadline(secs(5))]
    #[case::past_deadline(secs(6))]
    #[case::day_later(secs(86_400))]
    fn saturates_at_zero(#[case] elapsed: Duration) {
        let t0 = Instant::now();
        assert_eq!(cooled(t0, secs(5)).remaining(t0 + elapsed), Duration::ZERO);
    }
}
