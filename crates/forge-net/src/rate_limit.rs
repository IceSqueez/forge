use async_trait::async_trait;
use forge_types::RecoverMutex;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use thiserror::Error;

use crate::cooldown::Cooldown;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RateLimitError {
    #[error("client-side rate limit exhausted; no budget remaining")]
    Exhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimitOutcome {
    Granted,
    Throttled { wait_for: Duration },
    Exhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RateLimitUsage {
    pub used: Option<u32>,
    pub capacity: Option<u32>,
    pub resets_in: Option<Duration>,
}

#[async_trait]
pub trait RateLimiter: Send + Sync {
    async fn acquire(&self, weight: u32) -> Result<RateLimitOutcome, RateLimitError>;
    async fn observe_remote_throttle(&self, retry_after: Duration);

    fn usage(&self) -> RateLimitUsage {
        RateLimitUsage::default()
    }
}

pub(crate) const MAX_THROTTLE_WAIT: Duration = Duration::from_secs(10);
pub(crate) const MAX_ACQUIRE_ATTEMPTS: u32 = 3;
pub const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(30);

#[cfg(test)]
pub(crate) async fn acquire_or_wait(
    limiter: &dyn RateLimiter,
    weight: u32,
) -> Result<(), RateLimitError> {
    acquire_or_wait_within(limiter, weight, MAX_THROTTLE_WAIT).await
}

pub(crate) async fn acquire_or_wait_within(
    limiter: &dyn RateLimiter,
    weight: u32,
    max_wait: Duration,
) -> Result<(), RateLimitError> {
    let mut waited = Duration::ZERO;
    let mut attempts = 0;
    loop {
        match limiter.acquire(weight).await? {
            RateLimitOutcome::Granted => return Ok(()),
            RateLimitOutcome::Throttled { wait_for } => {
                attempts += 1;
                if attempts >= MAX_ACQUIRE_ATTEMPTS || waited >= max_wait {
                    return Err(RateLimitError::Exhausted);
                }
                let sleep_for = wait_for.min(max_wait);
                tokio::time::sleep(sleep_for).await;
                waited += sleep_for;
            }
            RateLimitOutcome::Exhausted => return Err(RateLimitError::Exhausted),
        }
    }
}

pub(crate) async fn acquire_without_wait(
    limiter: &dyn RateLimiter,
    weight: u32,
) -> Result<(), Option<Duration>> {
    match limiter.acquire(weight).await {
        Ok(RateLimitOutcome::Granted) => Ok(()),
        Ok(RateLimitOutcome::Throttled { wait_for }) => Err(Some(wait_for)),
        Ok(RateLimitOutcome::Exhausted) | Err(RateLimitError::Exhausted) => Err(None),
    }
}

pub struct TokenBucketRateLimiter {
    capacity: u32,
    refill_per: Duration,
    state: Mutex<BucketState>,
}

struct BucketState {
    tokens: f64,
    last_refill: Instant,
    cooldown: Cooldown,
}

impl TokenBucketRateLimiter {
    pub fn new(capacity: u32, refill_per: Duration) -> Self {
        Self::new_at(capacity, refill_per, runtime_now())
    }

    pub fn new_at(capacity: u32, refill_per: Duration, now: Instant) -> Self {
        Self {
            capacity,
            refill_per,
            state: Mutex::new(BucketState {
                tokens: f64::from(capacity),
                last_refill: now,
                cooldown: Cooldown::default(),
            }),
        }
    }

    pub fn acquire_at(&self, now: Instant, weight: u32) -> RateLimitOutcome {
        if weight > self.capacity {
            return RateLimitOutcome::Exhausted;
        }
        let mut state = self.lock_state();

        let cooling_for = state.cooldown.remaining(now);
        if cooling_for > Duration::ZERO {
            return RateLimitOutcome::Throttled {
                wait_for: cooling_for,
            };
        }

        self.refill(&mut state, now);
        let needed = f64::from(weight);
        if state.tokens >= needed {
            state.tokens -= needed;
            RateLimitOutcome::Granted
        } else {
            RateLimitOutcome::Throttled {
                wait_for: self.wait_for_tokens(state.tokens, weight),
            }
        }
    }

    pub fn observe_remote_throttle_at(&self, now: Instant, retry_after: Duration) {
        let mut state = self.lock_state();
        state.cooldown.extend(now, retry_after);
        state.tokens = 0.0;
        let refill_from = state
            .cooldown
            .deadline()
            .map_or(now, |deadline| deadline.max(now));
        state.last_refill = state.last_refill.max(refill_from);
    }

    fn usage_at(&self, now: Instant) -> RateLimitUsage {
        let state = self.lock_state();
        let current = self.current_tokens(&state, now);
        let used = (f64::from(self.capacity) - current).round().max(0.0) as u32;
        let rate = self.tokens_per_sec();
        let resets_in = if used == 0 || rate <= 0.0 {
            Duration::ZERO
        } else {
            state
                .last_refill
                .saturating_duration_since(now)
                .saturating_add(secs_to_duration(f64::from(used) / rate))
        };
        RateLimitUsage {
            used: Some(used),
            capacity: Some(self.capacity),
            resets_in: Some(resets_in),
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, BucketState> {
        self.state.lock_recover()
    }

    fn tokens_per_sec(&self) -> f64 {
        let secs = self.refill_per.as_secs_f64();
        if secs <= 0.0 {
            0.0
        } else {
            f64::from(self.capacity) / secs
        }
    }

    fn refill(&self, state: &mut BucketState, now: Instant) {
        state.tokens = self.current_tokens(state, now);
        state.last_refill = state.last_refill.max(now);
    }

    fn wait_for_tokens(&self, current: f64, weight: u32) -> Duration {
        let deficit = f64::from(weight) - current;
        let rate = self.tokens_per_sec();
        if deficit <= 0.0 || rate <= 0.0 {
            return Duration::ZERO;
        }
        secs_to_duration(deficit / rate)
    }

    fn current_tokens(&self, state: &BucketState, now: Instant) -> f64 {
        let elapsed = now.saturating_duration_since(state.last_refill);
        let gained = elapsed.as_secs_f64() * self.tokens_per_sec();
        (state.tokens + gained).min(f64::from(self.capacity))
    }
}

fn runtime_now() -> Instant {
    tokio::time::Instant::now().into_std()
}

fn secs_to_duration(secs: f64) -> Duration {
    Duration::try_from_secs_f64(secs).unwrap_or(Duration::MAX)
}

#[async_trait]
impl RateLimiter for TokenBucketRateLimiter {
    async fn acquire(&self, weight: u32) -> Result<RateLimitOutcome, RateLimitError> {
        Ok(self.acquire_at(runtime_now(), weight))
    }

    async fn observe_remote_throttle(&self, retry_after: Duration) {
        self.observe_remote_throttle_at(runtime_now(), retry_after);
    }

    fn usage(&self) -> RateLimitUsage {
        self.usage_at(runtime_now())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::test_support::RecordingRateLimiter;

    const HOUR: Duration = Duration::from_secs(3_600);

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn bucket(capacity: u32, refill_per: Duration) -> (TokenBucketRateLimiter, Instant) {
        let t0 = Instant::now();
        (TokenBucketRateLimiter::new_at(capacity, refill_per, t0), t0)
    }

    fn wait_of(outcome: RateLimitOutcome) -> Duration {
        match outcome {
            RateLimitOutcome::Throttled { wait_for } => wait_for,
            other => panic!("expected Throttled, got {other:?}"),
        }
    }

    mod token_bucket {
        use super::*;

        #[rstest]
        #[case::below_capacity(4, RateLimitOutcome::Granted)]
        #[case::at_capacity(5, RateLimitOutcome::Granted)]
        #[case::over_capacity(6, RateLimitOutcome::Exhausted)]
        fn grants_weight_up_to_capacity(#[case] weight: u32, #[case] expected: RateLimitOutcome) {
            let (rl, t0) = bucket(5, HOUR);
            assert_eq!(rl.acquire_at(t0, weight), expected);
        }

        #[test]
        fn debits_full_weight() {
            let (rl, t0) = bucket(4, HOUR);
            assert_eq!(rl.acquire_at(t0, 3), RateLimitOutcome::Granted);
            assert!(matches!(
                rl.acquire_at(t0, 2),
                RateLimitOutcome::Throttled { .. }
            ));
            assert_eq!(rl.acquire_at(t0, 1), RateLimitOutcome::Granted);
        }

        #[rstest]
        #[case::from_empty(10, 3)]
        #[case::from_partial(8, 5)]
        fn throttle_wait_equals_deficit_refill_time(#[case] debited: u32, #[case] weight: u32) {
            let (rl, t0) = bucket(10, secs(10));
            assert_eq!(rl.acquire_at(t0, debited), RateLimitOutcome::Granted);
            assert_eq!(wait_of(rl.acquire_at(t0, weight)), secs(3));
        }

        #[test]
        fn refills_at_configured_rate() {
            let (rl, t0) = bucket(10, secs(10));
            assert_eq!(rl.acquire_at(t0, 10), RateLimitOutcome::Granted);
            assert_eq!(rl.acquire_at(t0 + secs(2), 2), RateLimitOutcome::Granted);
            assert!(matches!(
                rl.acquire_at(t0 + secs(2), 1),
                RateLimitOutcome::Throttled { .. }
            ));
        }

        #[test]
        fn never_overfills_past_capacity() {
            let (rl, t0) = bucket(3, secs(3));
            assert_eq!(rl.acquire_at(t0 + HOUR, 3), RateLimitOutcome::Granted);
            assert!(matches!(
                rl.acquire_at(t0 + HOUR, 1),
                RateLimitOutcome::Throttled { .. }
            ));
        }

        #[test]
        fn earlier_now_keeps_refill_clock() {
            let (rl, t0) = bucket(2, secs(2));
            assert_eq!(rl.acquire_at(t0, 2), RateLimitOutcome::Granted);
            assert_eq!(rl.acquire_at(t0 + secs(1), 1), RateLimitOutcome::Granted);
            assert!(matches!(
                rl.acquire_at(t0, 1),
                RateLimitOutcome::Throttled { .. }
            ));
            assert!(matches!(
                rl.acquire_at(t0 + secs(1), 1),
                RateLimitOutcome::Throttled { .. }
            ));
        }

        #[test]
        fn never_regenerates_when_refill_window_is_zero() {
            let (rl, t0) = bucket(1, Duration::ZERO);
            assert_eq!(rl.acquire_at(t0, 1), RateLimitOutcome::Granted);
            assert_eq!(wait_of(rl.acquire_at(t0 + HOUR, 1)), Duration::ZERO);
        }

        #[test]
        fn throttle_wait_saturates_when_refill_is_huge() {
            let (rl, t0) = bucket(1, Duration::MAX);
            assert_eq!(rl.acquire_at(t0, 1), RateLimitOutcome::Granted);
            assert!(wait_of(rl.acquire_at(t0, 1)) >= Duration::from_secs(u64::MAX >> 1));
        }
    }

    mod remote_throttle {
        use super::*;

        #[test]
        fn gates_acquires_until_cooldown_ends() {
            let (rl, t0) = bucket(10, secs(1));
            let one_token = Duration::from_millis(100);
            rl.observe_remote_throttle_at(t0, secs(8));
            assert_eq!(wait_of(rl.acquire_at(t0 + secs(3), 1)), secs(5));
            assert_eq!(wait_of(rl.acquire_at(t0 + secs(8), 1)), one_token);
            assert_eq!(
                rl.acquire_at(t0 + secs(8) + one_token, 1),
                RateLimitOutcome::Granted
            );
        }

        #[rstest]
        fn refills_from_deadline_without_burst(
            #[values(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10)] refill_steps: u32,
        ) {
            let one_token = Duration::from_millis(100);
            let (rl, t0) = bucket(10, secs(1));
            rl.observe_remote_throttle_at(t0, secs(60));
            let usage = rl.usage_at(t0 + secs(60) + one_token * refill_steps);
            assert_eq!(usage.used, Some(10 - refill_steps));
        }

        #[test]
        fn full_weight_at_deadline_waits_whole_refill_window() {
            let (rl, t0) = bucket(10, secs(1));
            rl.observe_remote_throttle_at(t0, secs(60));
            assert_eq!(wait_of(rl.acquire_at(t0 + secs(60), 10)), secs(1));
        }

        #[test]
        fn shorter_later_hint_keeps_refill_clock() {
            let (rl, t0) = bucket(10, secs(10));
            rl.observe_remote_throttle_at(t0, secs(30));
            rl.observe_remote_throttle_at(t0 + secs(10), secs(1));
            assert_eq!(wait_of(rl.acquire_at(t0 + secs(30), 1)), secs(1));
            assert_eq!(rl.usage_at(t0 + secs(33)).used, Some(7));
        }

        #[test]
        fn clamps_hint_to_cooldown_ceiling() {
            let (rl, t0) = bucket(10, secs(1));
            rl.observe_remote_throttle_at(t0, Duration::MAX);
            assert_eq!(wait_of(rl.acquire_at(t0, 1)), crate::MAX_REMOTE_COOLDOWN);
        }

        #[rstest]
        #[case::shorter_hint_keeps_cooldown(secs(30), secs(10), secs(1), secs(20))]
        #[case::longer_hint_extends_cooldown(secs(5), secs(1), secs(30), secs(30))]
        fn later_hint_sets_remaining_wait(
            #[case] first: Duration,
            #[case] later_at: Duration,
            #[case] later: Duration,
            #[case] expected_wait: Duration,
        ) {
            let (rl, t0) = bucket(10, secs(1));
            rl.observe_remote_throttle_at(t0, first);
            rl.observe_remote_throttle_at(t0 + later_at, later);
            assert_eq!(wait_of(rl.acquire_at(t0 + later_at, 1)), expected_wait);
        }

        #[test]
        fn drains_bucket_when_hint_is_zero() {
            let (rl, t0) = bucket(10, HOUR);
            rl.observe_remote_throttle_at(t0, Duration::ZERO);
            assert!(wait_of(rl.acquire_at(t0, 1)) > Duration::ZERO);
        }

        #[test]
        fn non_extending_hint_still_drains_tokens() {
            let (rl, t0) = bucket(10, secs(100));
            rl.observe_remote_throttle_at(t0, secs(60));
            rl.observe_remote_throttle_at(t0 + secs(59), secs(1));
            assert!(matches!(
                rl.acquire_at(t0 + secs(60), 1),
                RateLimitOutcome::Throttled { .. }
            ));
        }

        #[test]
        fn earlier_now_keeps_refill_clock() {
            let (rl, t0) = bucket(10, secs(10));
            rl.observe_remote_throttle_at(t0 + secs(5), Duration::ZERO);
            rl.observe_remote_throttle_at(t0, Duration::ZERO);
            assert_eq!(wait_of(rl.acquire_at(t0 + secs(5), 1)), secs(1));
        }
    }

    mod rate_limiter_trait {
        use super::*;

        #[tokio::test]
        async fn usage_reports_debited_weight() {
            let rl = TokenBucketRateLimiter::new(10, HOUR);
            rl.acquire(4).await.unwrap();

            assert_eq!(RateLimiter::usage(&rl).used, Some(4));
        }

        #[tokio::test]
        async fn remote_throttle_delays_acquire() {
            let rl = TokenBucketRateLimiter::new(10, secs(1));
            rl.observe_remote_throttle(secs(8)).await;
            let wait = wait_of(rl.acquire(1).await.unwrap());
            assert!(wait > Duration::ZERO && wait <= secs(8));
        }
    }

    mod usage {
        use super::*;

        #[rstest]
        #[case::fresh(0, Duration::ZERO)]
        #[case::partial(3, secs(3))]
        #[case::full(10, secs(10))]
        fn reflects_debited_weight(#[case] debited: u32, #[case] expected_reset: Duration) {
            let (rl, t0) = bucket(10, secs(10));
            if debited > 0 {
                assert_eq!(rl.acquire_at(t0, debited), RateLimitOutcome::Granted);
            }
            let usage = rl.usage_at(t0);
            assert_eq!(usage.used, Some(debited));
            assert_eq!(usage.capacity, Some(10));
            assert_eq!(usage.resets_in, Some(expected_reset));
        }

        #[rstest]
        #[case::at_throttle(0, 10, secs(40))]
        #[case::mid_cooldown(10, 10, secs(30))]
        #[case::last_second_of_cooldown(29, 10, secs(11))]
        #[case::at_deadline(30, 10, secs(10))]
        #[case::mid_refill(35, 5, secs(5))]
        #[case::fully_refilled(40, 0, Duration::ZERO)]
        fn reset_eta_includes_remaining_cooldown(
            #[case] at: u64,
            #[case] expected_used: u32,
            #[case] expected_reset: Duration,
        ) {
            let (rl, t0) = bucket(10, secs(10));
            rl.observe_remote_throttle_at(t0, secs(30));
            let usage = rl.usage_at(t0 + secs(at));
            assert_eq!(usage.used, Some(expected_used));
            assert_eq!(usage.resets_in, Some(expected_reset));
        }

        #[test]
        fn reset_eta_saturates_when_refill_is_huge() {
            let (rl, t0) = bucket(1, Duration::MAX);
            assert_eq!(rl.acquire_at(t0, 1), RateLimitOutcome::Granted);
            assert!(rl.usage_at(t0).resets_in.unwrap() >= Duration::from_secs(u64::MAX >> 1));
        }

        #[test]
        fn reset_eta_saturates_when_cooldown_plus_refill_overflows() {
            let (rl, t0) = bucket(1, Duration::MAX);
            rl.observe_remote_throttle_at(t0, secs(60));
            assert_eq!(rl.usage_at(t0).resets_in, Some(Duration::MAX));
        }

        #[test]
        fn reset_eta_is_zero_when_refill_window_is_zero() {
            let (rl, t0) = bucket(1, Duration::ZERO);
            assert_eq!(rl.acquire_at(t0, 1), RateLimitOutcome::Granted);
            assert_eq!(rl.usage_at(t0).resets_in, Some(Duration::ZERO));
        }

        #[test]
        fn reflects_refill_since_last_acquire() {
            let (rl, t0) = bucket(10, secs(10));
            assert_eq!(rl.acquire_at(t0, 10), RateLimitOutcome::Granted);
            let usage = rl.usage_at(t0 + secs(4));
            assert_eq!(usage.used, Some(6));
            assert_eq!(usage.resets_in, Some(secs(6)));
        }
    }

    fn throttled(secs: u64) -> Result<RateLimitOutcome, RateLimitError> {
        Ok(RateLimitOutcome::Throttled {
            wait_for: Duration::from_secs(secs),
        })
    }

    mod acquire_or_wait {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn returns_immediately_when_granted() {
            let rl = RecordingRateLimiter::granting();
            let started = tokio::time::Instant::now();
            assert_eq!(acquire_or_wait(&rl, 1).await, Ok(()));
            assert_eq!(started.elapsed(), Duration::ZERO);
        }

        #[tokio::test(start_paused = true)]
        async fn sleeps_throttle_wait_then_retries() {
            let rl = RecordingRateLimiter::granting().with_script([throttled(2)]);
            let started = tokio::time::Instant::now();
            assert_eq!(acquire_or_wait(&rl, 1).await, Ok(()));
            assert_eq!(started.elapsed(), Duration::from_secs(2));
        }

        #[tokio::test(start_paused = true)]
        async fn retries_with_caller_weight() {
            let rl = RecordingRateLimiter::granting().with_script([throttled(1)]);
            acquire_or_wait(&rl, 7).await.unwrap();
            assert_eq!(rl.acquired_weights(), vec![7, 7]);
        }

        #[tokio::test(start_paused = true)]
        async fn clamps_single_sleep_to_wait_ceiling() {
            let rl = RecordingRateLimiter::granting().with_script([throttled(600)]);
            let started = tokio::time::Instant::now();
            assert_eq!(acquire_or_wait(&rl, 1).await, Ok(()));
            assert_eq!(started.elapsed(), MAX_THROTTLE_WAIT);
        }

        #[tokio::test(start_paused = true)]
        async fn gives_up_after_attempt_cap() {
            let rl = RecordingRateLimiter::answering(throttled(1));
            assert_eq!(
                acquire_or_wait(&rl, 1).await,
                Err(RateLimitError::Exhausted)
            );
            assert_eq!(rl.acquire_count(), MAX_ACQUIRE_ATTEMPTS as usize);
        }

        #[tokio::test(start_paused = true)]
        async fn gives_up_when_wait_budget_is_spent() {
            let rl = RecordingRateLimiter::granting().with_script([throttled(10), throttled(1)]);
            assert_eq!(
                acquire_or_wait(&rl, 1).await,
                Err(RateLimitError::Exhausted)
            );
            assert_eq!(rl.acquire_count(), 2);
        }

        #[tokio::test(start_paused = true)]
        async fn keeps_retrying_just_under_wait_budget() {
            let rl = RecordingRateLimiter::granting().with_script([throttled(9), throttled(1)]);
            assert_eq!(acquire_or_wait(&rl, 1).await, Ok(()));
            assert_eq!(rl.acquire_count(), 3);
        }

        #[tokio::test(start_paused = true)]
        async fn fails_without_sleeping_when_exhausted() {
            let rl = RecordingRateLimiter::exhausted();
            let started = tokio::time::Instant::now();
            assert_eq!(
                acquire_or_wait(&rl, 1).await,
                Err(RateLimitError::Exhausted)
            );
            assert_eq!(started.elapsed(), Duration::ZERO);
        }

        #[tokio::test(start_paused = true)]
        async fn propagates_limiter_error_without_retry() {
            let rl = RecordingRateLimiter::failing();
            assert_eq!(
                acquire_or_wait(&rl, 1).await,
                Err(RateLimitError::Exhausted)
            );
            assert_eq!(rl.acquire_count(), 1);
        }
    }

    mod acquire_without_wait {
        use super::*;

        const WAIT: Duration = Duration::from_millis(42_137);

        #[rstest]
        #[case::granted(Ok(RateLimitOutcome::Granted), Ok(()))]
        #[case::throttled(Ok(RateLimitOutcome::Throttled { wait_for: WAIT }), Err(Some(WAIT)))]
        #[case::exhausted(Ok(RateLimitOutcome::Exhausted), Err(None))]
        #[case::limiter_error(Err(RateLimitError::Exhausted), Err(None))]
        #[tokio::test(start_paused = true)]
        async fn maps_outcome(
            #[case] answer: Result<RateLimitOutcome, RateLimitError>,
            #[case] expected: Result<(), Option<Duration>>,
        ) {
            let rl = RecordingRateLimiter::answering(answer);
            assert_eq!(acquire_without_wait(&rl, 3).await, expected);
        }

        #[rstest]
        #[case::granted(Ok(RateLimitOutcome::Granted))]
        #[case::throttled(Ok(RateLimitOutcome::Throttled { wait_for: WAIT }))]
        #[case::exhausted(Ok(RateLimitOutcome::Exhausted))]
        #[case::limiter_error(Err(RateLimitError::Exhausted))]
        #[tokio::test(start_paused = true)]
        async fn acquires_once_without_sleeping(
            #[case] answer: Result<RateLimitOutcome, RateLimitError>,
        ) {
            let rl = RecordingRateLimiter::answering(answer);
            let started = tokio::time::Instant::now();
            let _outcome = acquire_without_wait(&rl, 3).await;
            assert_eq!(started.elapsed(), Duration::ZERO);
            assert_eq!(rl.acquired_weights(), vec![3]);
        }
    }
}
