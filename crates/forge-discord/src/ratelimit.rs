use forge_types::RecoverMutex;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use forge_net::{Cooldown, MAX_REMOTE_COOLDOWN, RateLimitError, RateLimiter};

#[derive(Debug, Clone)]
pub(crate) struct DiscordBucket {
    pub(crate) limit: u32,
    pub(crate) remaining: u32,
    pub(crate) reset_after: Duration,
    pub(crate) updated_at: Instant,
    cooldown: Cooldown,
}

#[derive(Debug)]
pub(crate) enum RateLimitOutcome {
    Granted,
    Throttled { wait_for: Duration },
}

impl DiscordBucket {
    pub(crate) fn new_at(now: Instant) -> Self {
        Self {
            limit: 0,
            remaining: 0,
            reset_after: Duration::ZERO,
            updated_at: now,
            cooldown: Cooldown::default(),
        }
    }

    pub(crate) fn check(&mut self, now: Instant) -> RateLimitOutcome {
        let cooling_for = self.cooldown.remaining(now);
        if cooling_for > Duration::ZERO {
            return RateLimitOutcome::Throttled {
                wait_for: cooling_for,
            };
        }
        if self.limit == 0 {
            return RateLimitOutcome::Granted;
        }
        let mut elapsed = now.saturating_duration_since(self.updated_at);
        if elapsed >= self.reset_after {
            self.remaining = self.limit;
            self.updated_at = self.updated_at.max(now);
            elapsed = Duration::ZERO;
        }
        if self.remaining == 0 {
            let wait_for = self.reset_after.saturating_sub(elapsed);
            return RateLimitOutcome::Throttled { wait_for };
        }
        self.remaining = self.remaining.saturating_sub(1);
        RateLimitOutcome::Granted
    }

    pub(crate) fn update_from_headers(
        &mut self,
        now: Instant,
        limit: u32,
        remaining: u32,
        reset_after_secs: f64,
    ) {
        self.limit = limit;
        self.remaining = remaining;
        self.reset_after = reset_window(reset_after_secs);
        self.updated_at = now;
    }

    pub(crate) fn observe_remote_throttle(&mut self, now: Instant, retry_after: Duration) {
        self.cooldown.extend(now, retry_after);
        self.remaining = 0;
        self.reset_after = self.cooldown.remaining(now);
        self.updated_at = now;
    }

    pub(crate) fn reset_hint_secs(&self, now: Instant) -> Option<f64> {
        let window_left = if self.remaining == 0 && self.limit > 0 {
            self.reset_after
                .saturating_sub(now.saturating_duration_since(self.updated_at))
        } else {
            Duration::ZERO
        };
        let wait = window_left.max(self.cooldown.remaining(now));
        (wait > Duration::ZERO).then_some(wait.as_secs_f64())
    }
}

fn reset_window(reset_after_secs: f64) -> Duration {
    if reset_after_secs.is_nan() || reset_after_secs <= 0.0 {
        return Duration::ZERO;
    }
    Duration::try_from_secs_f64(reset_after_secs)
        .unwrap_or(Duration::MAX)
        .min(MAX_REMOTE_COOLDOWN)
}

pub(crate) struct DiscordRateLimiter {
    buckets: HashMap<String, DiscordBucket>,
    global: Cooldown,
}

impl DiscordRateLimiter {
    pub(crate) fn new() -> Self {
        Self {
            buckets: HashMap::new(),
            global: Cooldown::default(),
        }
    }

    fn bucket(&mut self, now: Instant, name: &str) -> &mut DiscordBucket {
        self.buckets
            .entry(name.to_owned())
            .or_insert_with(|| DiscordBucket::new_at(now))
    }

    pub(crate) fn acquire(&mut self, now: Instant, name: &str) -> RateLimitOutcome {
        self.bucket(now, name).check(now)
    }

    pub(crate) fn record_response(
        &mut self,
        now: Instant,
        name: &str,
        limit: u32,
        remaining: u32,
        reset_after_secs: f64,
    ) {
        self.bucket(now, name)
            .update_from_headers(now, limit, remaining, reset_after_secs);
    }

    pub(crate) fn observe_global_throttle(&mut self, now: Instant, duration: Duration) {
        self.global.extend(now, duration);
    }

    pub(crate) fn observe_remote_throttle(
        &mut self,
        now: Instant,
        name: &str,
        retry_after: Duration,
    ) {
        self.bucket(now, name)
            .observe_remote_throttle(now, retry_after);
    }

    pub(crate) fn global_wait_duration(&self, now: Instant) -> Option<Duration> {
        let wait = self.global.remaining(now);
        (wait > Duration::ZERO).then_some(wait)
    }

    pub(crate) fn budget(&self, name: &str) -> (u64, u64) {
        self.buckets
            .get(name)
            .map_or((0, 0), |b| (b.remaining as u64, b.limit as u64))
    }

    pub(crate) fn reset_hint_secs(&self, now: Instant, name: &str) -> Option<f64> {
        self.buckets.get(name)?.reset_hint_secs(now)
    }
}

pub(crate) type SharedDiscordRateLimiter = Arc<Mutex<DiscordRateLimiter>>;

pub(crate) struct GlobalThrottleGate {
    limiter: SharedDiscordRateLimiter,
}

impl GlobalThrottleGate {
    pub(crate) fn new(limiter: SharedDiscordRateLimiter) -> Self {
        Self { limiter }
    }
}

#[async_trait]
impl RateLimiter for GlobalThrottleGate {
    async fn acquire(&self, _weight: u32) -> Result<forge_net::RateLimitOutcome, RateLimitError> {
        let global_wait = self
            .limiter
            .lock_recover()
            .global_wait_duration(Instant::now());
        Ok(
            global_wait.map_or(forge_net::RateLimitOutcome::Granted, |wait_for| {
                forge_net::RateLimitOutcome::Throttled { wait_for }
            }),
        )
    }

    async fn observe_remote_throttle(&self, _retry_after: Duration) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn wait_of(outcome: RateLimitOutcome) -> Duration {
        match outcome {
            RateLimitOutcome::Throttled { wait_for } => wait_for,
            RateLimitOutcome::Granted => panic!("expected Throttled, got Granted"),
        }
    }

    fn granted(outcome: RateLimitOutcome) -> bool {
        matches!(outcome, RateLimitOutcome::Granted)
    }

    mod bucket {
        use rstest::rstest;

        use super::*;

        #[test]
        fn grants_without_header_state() {
            let t0 = Instant::now();

            assert!(granted(DiscordBucket::new_at(t0).check(t0)));
        }

        #[test]
        fn grant_debits_one_from_remaining() {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);
            b.update_from_headers(t0, 5, 1, 3600.0);

            assert!(granted(b.check(t0)));
            assert_eq!(wait_of(b.check(t0)), secs(3600));
        }

        #[test]
        fn exhausted_waits_out_window_then_refills() {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);
            b.update_from_headers(t0, 5, 0, 10.0);

            assert_eq!(wait_of(b.check(t0 + secs(4))), secs(6));
            assert!(granted(b.check(t0 + secs(10))));
        }

        #[rstest]
        #[case::at_window_edge(secs(10))]
        #[case::after_long_idle(secs(25))]
        #[case::after_day_idle(secs(86_400))]
        fn stale_refill_opens_one_window_from_refill_moment(#[case] refill_at: Duration) {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);
            b.update_from_headers(t0, 3, 0, 10.0);
            let r = t0 + refill_at;
            for _ in 0..3 {
                assert!(granted(b.check(r)));
            }

            assert_eq!(wait_of(b.check(r)), secs(10));
            assert_eq!(wait_of(b.check(r + secs(5))), secs(5));
            assert_eq!(b.reset_hint_secs(r + secs(5)), Some(5.0));
            assert!(granted(b.check(r + secs(10))));
        }

        #[test]
        fn earlier_now_never_moves_window_back() {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);
            b.update_from_headers(t0, 2, 0, 10.0);
            assert!(granted(b.check(t0 + secs(20))));
            assert!(granted(b.check(t0 + secs(12))));

            assert_eq!(wait_of(b.check(t0 + secs(12))), secs(10));
            assert_eq!(wait_of(b.check(t0 + secs(25))), secs(5));
            assert!(granted(b.check(t0 + secs(30))));
        }

        #[test]
        fn zero_window_refills_on_every_check() {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);
            b.update_from_headers(t0, 2, 0, 0.0);

            let grants = (0..5).filter(|_| granted(b.check(t0))).count();

            assert_eq!(grants, 5);
        }

        #[test]
        fn zero_window_reports_no_reset_hint() {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);
            b.update_from_headers(t0, 2, 0, 0.0);

            assert_eq!(b.reset_hint_secs(t0), None);
        }

        #[test]
        fn remote_throttle_gates_without_header_state() {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);
            b.observe_remote_throttle(t0, secs(5));

            assert_eq!(wait_of(b.check(t0 + secs(1))), secs(4));
            assert!(granted(b.check(t0 + secs(5))));
        }

        #[rstest]
        #[case::nan(f64::NAN, Duration::ZERO)]
        #[case::neg_infinity(f64::NEG_INFINITY, Duration::ZERO)]
        #[case::negative(-1.0, Duration::ZERO)]
        #[case::zero(0.0, Duration::ZERO)]
        #[case::quarter_second(0.25, Duration::from_millis(250))]
        #[case::at_cap(3600.0, MAX_REMOTE_COOLDOWN)]
        #[case::over_cap(3600.5, MAX_REMOTE_COOLDOWN)]
        #[case::huge(1e300, MAX_REMOTE_COOLDOWN)]
        #[case::infinity(f64::INFINITY, MAX_REMOTE_COOLDOWN)]
        fn header_window_is_clamped(#[case] window: f64, #[case] expected: Duration) {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);

            b.update_from_headers(t0, 5, 0, window);

            assert_eq!(b.reset_after, expected);
        }

        #[rstest]
        #[case::nan(f64::NAN)]
        #[case::neg_infinity(f64::NEG_INFINITY)]
        #[case::negative(-1.0)]
        fn invalid_window_does_not_lock(#[case] window: f64) {
            let t0 = Instant::now();
            let mut b = DiscordBucket::new_at(t0);
            b.update_from_headers(t0, 5, 0, window);

            assert!(granted(b.check(t0)));
        }
    }

    mod limiter {
        use rstest::rstest;

        use super::*;

        #[test]
        fn remote_throttle_gates_unseen_webhook() {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();

            rl.observe_remote_throttle(t0, "alerts", secs(5));

            assert_eq!(wait_of(rl.acquire(t0, "alerts")), secs(5));
        }

        #[test]
        fn remote_throttle_leaves_other_webhooks_free() {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();

            rl.observe_remote_throttle(t0, "alerts", secs(5));

            assert!(granted(rl.acquire(t0, "clips")));
        }

        #[test]
        fn header_update_keeps_active_remote_throttle() {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.observe_remote_throttle(t0, "alerts", secs(10));

            rl.record_response(t0 + secs(1), "alerts", 5, 5, 0.5);

            assert_eq!(wait_of(rl.acquire(t0 + secs(2), "alerts")), secs(8));
        }

        #[test]
        fn shorter_later_remote_throttle_keeps_longer_cooldown() {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.observe_remote_throttle(t0, "alerts", secs(30));

            rl.observe_remote_throttle(t0 + secs(10), "alerts", secs(1));

            assert_eq!(wait_of(rl.acquire(t0 + secs(10), "alerts")), secs(20));
        }

        #[test]
        fn remote_throttle_zeroes_budget() {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.record_response(t0, "alerts", 5, 3, 1.0);

            rl.observe_remote_throttle(t0, "alerts", secs(2));

            assert_eq!(rl.budget("alerts"), (0, 5));
        }

        #[test]
        fn buckets_are_per_webhook() {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.record_response(t0, "alerts", 5, 2, 3600.0);
            rl.record_response(t0, "clips", 5, 0, 3600.0);

            assert_eq!(
                (
                    granted(rl.acquire(t0, "alerts")),
                    granted(rl.acquire(t0, "clips"))
                ),
                (true, false)
            );
        }

        #[rstest]
        #[case::known_webhook("alerts", (3, 5))]
        #[case::unknown_is_zero("unknown", (0, 0))]
        fn budget_reports_remaining_of_limit(#[case] webhook: &str, #[case] expected: (u64, u64)) {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.record_response(t0, "alerts", 5, 3, 1.0);

            assert_eq!(rl.budget(webhook), expected);
        }

        #[rstest]
        #[case::no_state(None, None, None)]
        #[case::budget_left_without_cooldown(None, Some((3, 30.0)), None)]
        #[case::exhausted_window_only(None, Some((0, 30.0)), Some(30.0))]
        #[case::cooldown_only(Some(20), None, Some(20.0))]
        #[case::window_longer_than_cooldown(Some(10), Some((0, 30.0)), Some(30.0))]
        #[case::cooldown_longer_than_window(Some(20), Some((0, 5.0)), Some(20.0))]
        fn reset_hint_is_longer_of_window_or_cooldown(
            #[case] cooldown: Option<u64>,
            #[case] headers: Option<(u32, f64)>,
            #[case] expected: Option<f64>,
        ) {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.record_response(t0, "alerts", 0, 0, 0.0);
            if let Some(cooldown) = cooldown {
                rl.observe_remote_throttle(t0, "alerts", secs(cooldown));
            }
            if let Some((remaining, window)) = headers {
                rl.record_response(t0, "alerts", 5, remaining, window);
            }

            assert_eq!(rl.reset_hint_secs(t0, "alerts"), expected);
        }

        #[test]
        fn reset_hint_keeps_cooldown_with_budget_left() {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.observe_remote_throttle(t0, "alerts", secs(20));
            rl.record_response(t0, "alerts", 5, 3, 1.0);

            assert_eq!(rl.reset_hint_secs(t0 + secs(5), "alerts"), Some(15.0));
        }

        #[rstest]
        #[case::mid_window("alerts", 4, Some(6.0))]
        #[case::after_expiry("alerts", 10, None)]
        #[case::unknown_webhook("unknown", 0, None)]
        fn reset_hint_counts_down(
            #[case] webhook: &str,
            #[case] elapsed: u64,
            #[case] expected: Option<f64>,
        ) {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.record_response(t0, "alerts", 5, 0, 10.0);

            assert_eq!(rl.reset_hint_secs(t0 + secs(elapsed), webhook), expected);
        }

        #[rstest]
        #[case::shorter_later_hint(secs(30), secs(5), Some(secs(29)))]
        #[case::longer_later_hint(secs(30), secs(60), Some(secs(60)))]
        #[case::huge_later_hint_capped(secs(30), Duration::MAX, Some(MAX_REMOTE_COOLDOWN))]
        #[case::zero_hints(Duration::ZERO, Duration::ZERO, None)]
        fn global_throttle_extends_monotonically(
            #[case] first: Duration,
            #[case] second: Duration,
            #[case] expected: Option<Duration>,
        ) {
            let t0 = Instant::now();
            let later = t0 + secs(1);
            let mut rl = DiscordRateLimiter::new();
            rl.observe_global_throttle(t0, first);

            rl.observe_global_throttle(later, second);

            assert_eq!(rl.global_wait_duration(later), expected);
        }

        #[test]
        fn global_throttle_clears_after_deadline() {
            let t0 = Instant::now();
            let mut rl = DiscordRateLimiter::new();
            rl.observe_global_throttle(t0, secs(30));

            assert_eq!(rl.global_wait_duration(t0 + secs(29)), Some(secs(1)));
            assert_eq!(rl.global_wait_duration(t0 + secs(30)), None);
        }
    }
}
