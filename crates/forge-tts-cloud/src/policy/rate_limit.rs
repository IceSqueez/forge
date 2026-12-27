use std::time::{Duration, Instant};

use async_trait::async_trait;
use forge_net::{RateLimitError, RateLimitOutcome, RateLimiter, TokenBucketRateLimiter};

pub(crate) const EXHAUSTED_THRESHOLD: Duration = Duration::from_secs(60);
const SYNTHESIS_BURST: u32 = 10;
const SYNTHESIS_REFILL_WINDOW: Duration = Duration::from_secs(1);
const NON_DEBITING_WEIGHT: u32 = 0;

pub(crate) struct SynthesisRateLimiter {
    bucket: TokenBucketRateLimiter,
}

impl SynthesisRateLimiter {
    pub(crate) fn new() -> Self {
        Self::new_at(runtime_now())
    }

    fn new_at(now: Instant) -> Self {
        Self {
            bucket: TokenBucketRateLimiter::new_at(SYNTHESIS_BURST, SYNTHESIS_REFILL_WINDOW, now),
        }
    }

    fn acquire_at(&self, now: Instant, weight: u32) -> RateLimitOutcome {
        match self.bucket.acquire_at(now, weight) {
            RateLimitOutcome::Throttled { wait_for } if wait_for > EXHAUSTED_THRESHOLD => {
                RateLimitOutcome::Exhausted
            }
            outcome => outcome,
        }
    }

    pub(crate) fn observe_remote_throttle_at(&self, now: Instant, retry_after: Duration) {
        self.bucket.observe_remote_throttle_at(now, retry_after);
    }

    pub(crate) fn cooldown_remaining(&self) -> Duration {
        self.cooldown_remaining_at(runtime_now())
    }

    fn cooldown_remaining_at(&self, now: Instant) -> Duration {
        match self.bucket.acquire_at(now, NON_DEBITING_WEIGHT) {
            RateLimitOutcome::Throttled { wait_for } => wait_for,
            RateLimitOutcome::Granted | RateLimitOutcome::Exhausted => Duration::ZERO,
        }
    }
}

impl Default for SynthesisRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

fn runtime_now() -> Instant {
    tokio::time::Instant::now().into_std()
}

#[async_trait]
impl RateLimiter for SynthesisRateLimiter {
    async fn acquire(&self, weight: u32) -> Result<RateLimitOutcome, RateLimitError> {
        Ok(self.acquire_at(runtime_now(), weight))
    }

    async fn observe_remote_throttle(&self, retry_after: Duration) {
        self.observe_remote_throttle_at(runtime_now(), retry_after);
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn limiter() -> (SynthesisRateLimiter, Instant) {
        let t0 = Instant::now();
        (SynthesisRateLimiter::new_at(t0), t0)
    }

    fn wait_of(outcome: RateLimitOutcome) -> Duration {
        match outcome {
            RateLimitOutcome::Throttled { wait_for } => wait_for,
            other => panic!("expected Throttled, got {other:?}"),
        }
    }

    mod acquire {
        use super::*;

        #[rstest]
        #[case::single(1)]
        #[case::whole_burst(SYNTHESIS_BURST)]
        fn grants_fresh_limiter_up_to_burst(#[case] weight: u32) {
            let (lim, t0) = limiter();

            assert_eq!(lim.acquire_at(t0, weight), RateLimitOutcome::Granted);
        }

        #[test]
        fn exhausts_on_weight_past_burst() {
            let (lim, t0) = limiter();

            assert_eq!(
                lim.acquire_at(t0, SYNTHESIS_BURST + 1),
                RateLimitOutcome::Exhausted
            );
        }

        #[rstest]
        #[case::well_inside(secs(10))]
        #[case::at_threshold(EXHAUSTED_THRESHOLD)]
        fn throttles_for_remote_hint_up_to_threshold(#[case] hint: Duration) {
            let (lim, t0) = limiter();
            lim.observe_remote_throttle_at(t0, hint);

            assert_eq!(
                lim.acquire_at(t0, 1),
                RateLimitOutcome::Throttled { wait_for: hint }
            );
        }

        #[rstest]
        #[case::one_second_past(EXHAUSTED_THRESHOLD + secs(1))]
        #[case::duration_max(Duration::MAX)]
        fn exhausts_for_remote_hint_past_threshold(#[case] hint: Duration) {
            let (lim, t0) = limiter();
            lim.observe_remote_throttle_at(t0, hint);

            assert_eq!(lim.acquire_at(t0, 1), RateLimitOutcome::Exhausted);
        }

        #[test]
        fn exhausted_wait_turns_throttled_once_inside_threshold() {
            let (lim, t0) = limiter();
            lim.observe_remote_throttle_at(t0, secs(90));

            assert_eq!(wait_of(lim.acquire_at(t0 + secs(30), 1)), secs(60));
        }

        #[tokio::test(start_paused = true)]
        async fn trait_path_follows_tokio_clock() {
            let lim = SynthesisRateLimiter::new();
            let one_token = SYNTHESIS_REFILL_WINDOW / SYNTHESIS_BURST;
            lim.observe_remote_throttle(secs(5)).await;

            tokio::time::advance(secs(5) + one_token).await;

            assert_eq!(lim.acquire(1).await.unwrap(), RateLimitOutcome::Granted);
        }
    }

    mod cooldown_remaining {
        use super::*;

        #[test]
        fn is_zero_on_idle_limiter() {
            let (lim, t0) = limiter();

            assert_eq!(lim.cooldown_remaining_at(t0), Duration::ZERO);
        }

        #[rstest]
        #[case::inside_threshold(secs(10))]
        #[case::past_threshold(secs(90))]
        fn reports_remote_floor(#[case] hint: Duration) {
            let (lim, t0) = limiter();
            lim.observe_remote_throttle_at(t0, hint);

            assert_eq!(lim.cooldown_remaining_at(t0), hint);
        }

        #[test]
        fn takes_no_token_from_burst() {
            let (lim, t0) = limiter();
            for _ in 0..SYNTHESIS_BURST {
                lim.cooldown_remaining_at(t0);
            }

            assert_eq!(
                lim.acquire_at(t0, SYNTHESIS_BURST),
                RateLimitOutcome::Granted
            );
        }
    }
}
