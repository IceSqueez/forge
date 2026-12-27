use std::time::Duration;

use rand::{Rng, RngExt};

pub const DEFAULT_BASE: Duration = Duration::from_millis(250);
pub const DEFAULT_CAP: Duration = Duration::from_secs(60);

pub struct Backoff {
    base_ms: u64,
    cap_ms: u64,
    attempt: u32,
}

impl Backoff {
    pub fn new(base: Duration, cap: Duration) -> Self {
        Self {
            base_ms: u64::try_from(base.as_millis()).unwrap_or(u64::MAX),
            cap_ms: u64::try_from(cap.as_millis()).unwrap_or(u64::MAX),
            attempt: 0,
        }
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    pub fn next_delay(&mut self) -> Duration {
        self.next_delay_with(&mut rand::rng())
    }

    fn next_delay_with(&mut self, rng: &mut impl Rng) -> Duration {
        let ceiling = self.ceiling_ms();
        self.attempt = self.attempt.saturating_add(1);
        Duration::from_millis(rng.random_range(0..=ceiling))
    }

    fn ceiling_ms(&self) -> u64 {
        self.base_ms
            .saturating_mul(1u64.checked_shl(self.attempt.min(32)).unwrap_or(u64::MAX))
            .min(self.cap_ms)
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new(DEFAULT_BASE, DEFAULT_CAP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod next_delay {
        use rstest::rstest;

        use super::*;

        #[test]
        fn stays_within_doubling_ceiling() {
            let ceilings_ms = [
                100, 200, 400, 800, 1600, 3200, 3200, 3200, 3200, 3200, 3200, 3200,
            ];
            for _ in 0..64 {
                let mut backoff =
                    Backoff::new(Duration::from_millis(100), Duration::from_millis(3200));
                for (attempt, ceiling) in ceilings_ms.into_iter().enumerate() {
                    let delay_ms = backoff.next_delay().as_millis() as u64;
                    assert!(
                        delay_ms <= ceiling,
                        "attempt {attempt}: {delay_ms}ms exceeded ceiling {ceiling}ms"
                    );
                }
            }
        }

        #[test]
        fn ceiling_grows_past_base_on_later_attempts() {
            let mut backoff = Backoff::new(Duration::from_millis(100), Duration::from_secs(3_600));
            for _ in 0..10 {
                backoff.next_delay();
            }
            let grew = (0..64).any(|_| backoff.next_delay() > Duration::from_millis(100));
            assert!(grew, "ceiling never rose above the 100ms base");
        }

        #[rstest]
        #[case::base_above_cap(Duration::from_secs(5), Duration::from_millis(100), 16)]
        #[case::shift_overflow(
            Duration::from_millis(5_000_000_000),
            Duration::from_millis(60_000),
            40
        )]
        fn never_exceeds_cap(#[case] base: Duration, #[case] cap: Duration, #[case] attempts: u32) {
            let mut backoff = Backoff::new(base, cap);
            for attempt in 0..attempts {
                let delay = backoff.next_delay();
                assert!(
                    delay <= cap,
                    "attempt {attempt}: {delay:?} exceeded {cap:?}"
                );
            }
        }

        #[test]
        fn is_zero_when_base_is_zero() {
            let mut backoff = Backoff::new(Duration::ZERO, Duration::from_secs(60));
            for _ in 0..40 {
                assert_eq!(backoff.next_delay(), Duration::ZERO);
            }
        }
    }

    mod reset {
        use super::*;

        #[test]
        fn returns_ceiling_from_cap_to_base() {
            let base = Duration::from_millis(100);
            let cap = Duration::from_millis(60_000);
            let mut backoff = Backoff::new(base, cap);
            for _ in 0..12 {
                backoff.next_delay();
            }
            for _ in 0..256 {
                backoff.reset();
                let delay_ms = backoff.next_delay().as_millis() as u64;
                assert!(
                    delay_ms <= 100,
                    "after reset delay {delay_ms}ms exceeded base ceiling 100ms"
                );
            }
        }

        #[test]
        fn zeroes_attempt_counter() {
            let mut backoff = Backoff::new(Duration::from_millis(10), Duration::from_millis(100));
            for _ in 0..5 {
                backoff.next_delay();
            }
            backoff.reset();
            assert_eq!(backoff.attempt(), 0);
        }
    }

    mod attempt {
        use super::*;

        #[test]
        fn increments_per_delay() {
            let mut backoff = Backoff::new(Duration::from_millis(10), Duration::from_millis(100));
            assert_eq!(backoff.attempt(), 0);
            for expected in 1..=5u32 {
                backoff.next_delay();
                assert_eq!(backoff.attempt(), expected);
            }
        }
    }

    mod default_curve {
        use super::*;

        #[test]
        fn first_delay_stays_within_base() {
            for _ in 0..64 {
                let mut backoff = Backoff::default();
                assert!(backoff.next_delay().as_millis() as u64 <= 250);
            }
        }

        #[test]
        fn never_exceeds_cap() {
            for _ in 0..64 {
                let mut backoff = Backoff::default();
                for _ in 0..40 {
                    assert!(backoff.next_delay().as_millis() as u64 <= 60_000);
                }
            }
        }
    }
}
