use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use forge_speech_types::EngineId;
use forge_speech_types::PcmBuffer;
use forge_tts_core::ENGINE_SYNTHESIS_BUDGET;
use forge_tts_core::TtsError;

use crate::network::ceil_secs;
use crate::policy::rate_limit::EXHAUSTED_THRESHOLD;
use crate::policy::rate_limit::SynthesisRateLimiter;

const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_MAX_RETRIES: u32 = 3;
const BACKOFF: [Duration; 3] = [
    Duration::from_millis(250),
    Duration::from_secs(1),
    Duration::from_secs(4),
];

#[derive(Clone)]
pub(crate) struct RetryConfig {
    attempt_timeout: Duration,
    total_budget: Duration,
    max_retries: u32,
    cooldown: Option<Arc<SynthesisRateLimiter>>,
}

impl RetryConfig {
    pub(crate) fn paced_by(limiter: Arc<SynthesisRateLimiter>) -> Self {
        Self {
            cooldown: Some(limiter),
            ..Self::default()
        }
    }
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self {
            attempt_timeout: DEFAULT_REQUEST_TIMEOUT,
            total_budget: ENGINE_SYNTHESIS_BUDGET,
            max_retries: DEFAULT_MAX_RETRIES,
            cooldown: None,
        }
    }
}

impl fmt::Debug for RetryConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RetryConfig")
            .field("attempt_timeout", &self.attempt_timeout)
            .field("total_budget", &self.total_budget)
            .field("max_retries", &self.max_retries)
            .field("paced", &self.cooldown.is_some())
            .finish()
    }
}

fn is_retryable(err: &TtsError) -> bool {
    matches!(err, TtsError::NetworkFailed(_) | TtsError::Io(_))
}

async fn sit_out_cooldown(cfg: &RetryConfig, deadline: Instant) -> Result<(), TtsError> {
    let Some(limiter) = &cfg.cooldown else {
        return Ok(());
    };
    let remaining = limiter.cooldown_remaining();
    let budget_left = deadline.saturating_duration_since(Instant::now());
    if remaining > EXHAUSTED_THRESHOLD || (!remaining.is_zero() && remaining >= budget_left) {
        return Err(TtsError::RateLimited {
            retry_after_secs: ceil_secs(remaining),
        });
    }
    if !remaining.is_zero() {
        tokio::time::sleep(remaining).await;
    }
    Ok(())
}

pub(crate) async fn retry_synthesize<F, Fut>(
    engine_id: EngineId,
    cfg: RetryConfig,
    call: F,
) -> Result<PcmBuffer, TtsError>
where
    F: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = Result<PcmBuffer, TtsError>> + Send + 'static,
{
    let mut retry_count: u32 = 0;
    let deadline = Instant::now() + cfg.total_budget;

    loop {
        sit_out_cooldown(&cfg, deadline).await?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        let bounded_attempt = cfg.attempt_timeout.min(remaining);
        if bounded_attempt.is_zero() {
            return Err(budget_exhausted(cfg.total_budget));
        }
        let result = tokio::time::timeout(bounded_attempt, call()).await;

        match result {
            Err(_elapsed) => {
                return Err(budget_exhausted(bounded_attempt));
            }
            Ok(Ok(buf)) => return Ok(buf),
            Ok(Err(TtsError::RateLimited { retry_after_secs })) => {
                retry_count += 1;
                if retry_count > cfg.max_retries {
                    tracing::warn!(
                        engine = %engine_id.0,
                        retry_count,
                        "rate limit retries exhausted"
                    );
                    return Err(TtsError::RateLimited { retry_after_secs });
                }
                let wait =
                    Duration::from_secs(retry_after_secs).max(BACKOFF[backoff_index(retry_count)]);
                if wait > EXHAUSTED_THRESHOLD {
                    tracing::warn!(
                        engine = %engine_id.0,
                        retry_after_secs,
                        "rate limit wait is longer than the synthesis path waits"
                    );
                    return Err(TtsError::RateLimited { retry_after_secs });
                }
                if wait >= deadline.saturating_duration_since(Instant::now()) {
                    return Err(TtsError::RateLimited { retry_after_secs });
                }
                tokio::time::sleep(wait).await;
            }
            Ok(Err(e)) if !is_retryable(&e) => return Err(e),
            Ok(Err(e)) => {
                retry_count += 1;
                if retry_count > cfg.max_retries {
                    tracing::warn!(
                        engine = %engine_id.0,
                        retry_count,
                        error = %e,
                        "synthesis retries exhausted"
                    );
                    return Err(e);
                }
                let idx = backoff_index(retry_count);
                tracing::warn!(
                    engine = %engine_id.0,
                    retry_count,
                    error = %e,
                    backoff_ms = BACKOFF[idx].as_millis(),
                    "transient synthesis failure; retrying"
                );
                if BACKOFF[idx] >= deadline.saturating_duration_since(Instant::now()) {
                    return Err(e);
                }
                tokio::time::sleep(BACKOFF[idx]).await;
            }
        }
    }
}

fn budget_exhausted(spent: Duration) -> TtsError {
    TtsError::Timeout {
        ms: u64::try_from(spent.as_millis()).unwrap_or(u64::MAX),
    }
}

fn backoff_index(retry_count: u32) -> usize {
    (retry_count as usize)
        .saturating_sub(1)
        .min(BACKOFF.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use forge_speech_types::VoiceId;
    use rstest::rstest;
    use tokio::time::Instant;

    fn pcm() -> PcmBuffer {
        PcmBuffer::new(vec![], 16_000, 1)
    }

    fn engine() -> EngineId {
        EngineId("t".into())
    }

    struct Script {
        answers: Mutex<std::collections::VecDeque<Result<PcmBuffer, TtsError>>>,
        calls: Mutex<Vec<Instant>>,
    }

    impl Script {
        fn new(answers: Vec<Result<PcmBuffer, TtsError>>) -> Arc<Self> {
            Arc::new(Self {
                answers: Mutex::new(answers.into()),
                calls: Mutex::new(Vec::new()),
            })
        }

        fn gaps(&self) -> Vec<Duration> {
            self.calls
                .lock()
                .unwrap()
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .collect()
        }

        fn call_count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    async fn run(script: &Arc<Script>, cfg: RetryConfig) -> Result<PcmBuffer, TtsError> {
        let script = Arc::clone(script);
        retry_synthesize(engine(), cfg, move || {
            let script = Arc::clone(&script);
            async move {
                script.calls.lock().unwrap().push(Instant::now());
                script
                    .answers
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or_else(|| Ok(pcm()))
            }
        })
        .await
    }

    const LONG_BUDGET: Duration = Duration::from_secs(600);

    fn rate_limited(retry_after_secs: u64) -> Result<PcmBuffer, TtsError> {
        Err(TtsError::RateLimited { retry_after_secs })
    }

    fn network() -> Result<PcmBuffer, TtsError> {
        Err(TtsError::NetworkFailed("reset".into()))
    }

    fn paced(floor: Duration) -> (RetryConfig, Arc<SynthesisRateLimiter>) {
        let limiter = Arc::new(SynthesisRateLimiter::new());
        limiter.observe_remote_throttle_at(Instant::now().into_std(), floor);
        (RetryConfig::paced_by(Arc::clone(&limiter)), limiter)
    }

    async fn run_raising(
        script: &Arc<Script>,
        limiter: &Arc<SynthesisRateLimiter>,
        raise: Duration,
    ) -> Result<PcmBuffer, TtsError> {
        let script = Arc::clone(script);
        let limiter_in_call = Arc::clone(limiter);
        retry_synthesize(
            engine(),
            RetryConfig::paced_by(Arc::clone(limiter)),
            move || {
                let script = Arc::clone(&script);
                let limiter = Arc::clone(&limiter_in_call);
                async move {
                    let first = {
                        let mut calls = script.calls.lock().unwrap();
                        calls.push(Instant::now());
                        calls.len() == 1
                    };
                    if first {
                        limiter.observe_remote_throttle_at(Instant::now().into_std(), raise);
                    }
                    script
                        .answers
                        .lock()
                        .unwrap()
                        .pop_front()
                        .unwrap_or_else(|| Ok(pcm()))
                }
            },
        )
        .await
    }

    mod attempt {
        use super::*;

        async fn run_lasting(attempt: Duration) -> Result<PcmBuffer, TtsError> {
            retry_synthesize(engine(), RetryConfig::default(), move || async move {
                tokio::time::sleep(attempt).await;
                Ok::<_, TtsError>(pcm())
            })
            .await
        }

        #[tokio::test(start_paused = true)]
        async fn first_success_returns_without_waiting() {
            let script = Script::new(vec![]);
            let started = Instant::now();

            let result = run(&script, RetryConfig::default()).await;

            assert!(result.is_ok());
            assert_eq!(
                (script.call_count(), started.elapsed()),
                (1, Duration::ZERO)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn attempt_just_under_ten_seconds_succeeds() {
            let result = run_lasting(Duration::from_secs(10) - Duration::from_millis(1)).await;

            assert!(result.is_ok(), "{result:?}");
        }

        #[tokio::test(start_paused = true)]
        async fn attempt_past_ten_seconds_times_out_at_ten_seconds() {
            let started = Instant::now();

            let result = run_lasting(Duration::from_secs(10) + Duration::from_millis(1)).await;

            assert!(
                matches!(result, Err(TtsError::Timeout { ms: 10_000 })),
                "{result:?}"
            );
            assert_eq!(started.elapsed(), Duration::from_secs(10));
        }

        #[tokio::test(start_paused = true)]
        async fn timed_out_attempt_is_not_retried() {
            let calls = Arc::new(Mutex::new(0_usize));
            let counted = Arc::clone(&calls);
            let result = retry_synthesize(engine(), RetryConfig::default(), move || {
                let counted = Arc::clone(&counted);
                async move {
                    *counted.lock().unwrap() += 1;
                    std::future::pending::<Result<PcmBuffer, TtsError>>().await
                }
            })
            .await;

            assert!(matches!(result, Err(TtsError::Timeout { .. })));
            assert_eq!(*calls.lock().unwrap(), 1);
        }

        #[tokio::test(start_paused = true)]
        async fn total_budget_larger_than_attempt_timeout_does_not_extend_attempt() {
            let cfg = RetryConfig {
                total_budget: Duration::from_secs(25),
                attempt_timeout: Duration::from_secs(4),
                ..RetryConfig::default()
            };

            let result = retry_synthesize(engine(), cfg, || {
                std::future::pending::<Result<PcmBuffer, TtsError>>()
            })
            .await;

            assert!(
                matches!(result, Err(TtsError::Timeout { ms: 4_000 })),
                "{result:?}"
            );
        }
    }

    mod transient_failure {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn retries_on_backoff_schedule_then_surfaces() {
            let script = Script::new(vec![network(), network(), network(), network()]);

            let result = run(&script, RetryConfig::default()).await;

            assert!(matches!(result, Err(TtsError::NetworkFailed(_))));
            assert_eq!(script.gaps(), BACKOFF.to_vec());
        }

        #[tokio::test(start_paused = true)]
        async fn shares_one_retry_count_with_rate_limits() {
            let script = Script::new(vec![rate_limited(1), network(), rate_limited(1), network()]);

            let result = run(&script, RetryConfig::default()).await;

            assert!(matches!(result, Err(TtsError::NetworkFailed(_))));
            assert_eq!(script.call_count(), 4);
        }
    }

    mod permanent_failure {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn every_permanent_failure_is_returned_without_retry() {
            let failures = [
                TtsError::AuthFailed {
                    reason: "bad key".into(),
                },
                TtsError::QuotaExceeded {
                    id: engine(),
                    detail: "monthly limit reached".into(),
                },
                TtsError::InvalidVoice {
                    id: VoiceId("nope".into()),
                },
                TtsError::SynthesisFailed {
                    id: engine(),
                    detail: "HTTP 400".into(),
                },
                TtsError::EngineUnavailable {
                    id: engine(),
                    detail: "bad endpoint".into(),
                },
            ];
            let mut call_counts = Vec::new();

            for failure in failures {
                let script = Script::new(vec![Err(failure)]);
                let result = run(&script, RetryConfig::default()).await;
                call_counts.push((result.is_err(), script.call_count()));
            }

            assert_eq!(call_counts, [(true, 1); 5]);
        }
    }

    mod rate_limit {
        use super::*;

        fn ms(n: u64) -> Duration {
            Duration::from_millis(n)
        }

        fn secs(n: u64) -> Duration {
            Duration::from_secs(n)
        }

        #[rstest]
        #[case::zero_hints_follow_backoff(vec![0, 0], vec![ms(250), secs(1)])]
        #[case::short_hints_lose_to_longer_backoff(vec![1, 1, 1], vec![secs(1), secs(1), secs(4)])]
        #[case::long_hints_beat_backoff(vec![2, 3], vec![secs(2), secs(3)])]
        #[case::hint_at_wait_threshold(vec![60], vec![secs(60)])]
        #[tokio::test(start_paused = true)]
        async fn waits_longer_of_hint_and_backoff(
            #[case] hints: Vec<u64>,
            #[case] gaps: Vec<Duration>,
        ) {
            let script = Script::new(hints.iter().map(|&h| rate_limited(h)).collect());
            let cfg = RetryConfig {
                total_budget: LONG_BUDGET,
                ..RetryConfig::default()
            };

            let result = run(&script, cfg).await;

            assert!(result.is_ok(), "{result:?}");
            assert_eq!(script.gaps(), gaps);
        }

        #[tokio::test(start_paused = true)]
        async fn hint_over_wait_threshold_returns_rate_limited_at_once() {
            let script = Script::new(vec![rate_limited(61)]);
            let started = Instant::now();

            let result = run(&script, RetryConfig::default()).await;

            assert!(matches!(
                result,
                Err(TtsError::RateLimited {
                    retry_after_secs: 61
                })
            ));
            assert_eq!(
                (script.call_count(), started.elapsed()),
                (1, Duration::ZERO)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn retries_stop_after_max_retries_with_last_hint() {
            let script = Script::new(vec![
                rate_limited(1),
                rate_limited(1),
                rate_limited(1),
                rate_limited(5),
            ]);

            let result = run(&script, RetryConfig::default()).await;

            assert!(matches!(
                result,
                Err(TtsError::RateLimited {
                    retry_after_secs: 5
                })
            ));
            assert_eq!(script.call_count(), 4);
        }

        #[tokio::test(start_paused = true)]
        async fn wait_past_total_budget_fails_at_once_without_sleeping() {
            let cfg = RetryConfig {
                total_budget: Duration::from_secs(25),
                ..RetryConfig::default()
            };
            let started = Instant::now();

            let result = retry_synthesize(engine(), cfg, || async {
                Err(TtsError::RateLimited {
                    retry_after_secs: 40,
                })
            })
            .await;

            assert!(matches!(
                result,
                Err(TtsError::RateLimited {
                    retry_after_secs: 40
                })
            ));
            assert_eq!(started.elapsed(), Duration::ZERO);
        }
    }

    mod provider_cool_down {
        use super::*;

        #[rstest]
        #[case::none(Duration::ZERO)]
        #[case::one_millisecond(Duration::from_millis(1))]
        #[case::at_wait_threshold(EXHAUSTED_THRESHOLD)]
        #[tokio::test(start_paused = true)]
        async fn is_sat_out_before_first_attempt(#[case] floor: Duration) {
            let (cfg, _limiter) = paced(floor);
            let cfg = RetryConfig {
                total_budget: LONG_BUDGET,
                ..cfg
            };
            let script = Script::new(vec![]);
            let started = Instant::now();

            let result = run(&script, cfg).await;

            assert!(result.is_ok(), "{result:?}");
            let calls = script.calls.lock().unwrap().clone();
            assert_eq!(
                calls.iter().map(|call| *call - started).collect::<Vec<_>>(),
                [floor]
            );
        }

        #[rstest]
        #[case::one_millisecond_past(EXHAUSTED_THRESHOLD + Duration::from_millis(1), 61)]
        #[case::two_minutes_and_fraction(Duration::from_millis(120_500), 121)]
        #[tokio::test(start_paused = true)]
        async fn past_wait_threshold_returns_its_ceiling_without_calling_engine(
            #[case] floor: Duration,
            #[case] expected: u64,
        ) {
            let (cfg, _limiter) = paced(floor);
            let script = Script::new(vec![]);
            let started = Instant::now();

            let result = run(&script, cfg).await;

            assert!(
                matches!(result, Err(TtsError::RateLimited { retry_after_secs }) if retry_after_secs == expected),
                "{result:?}"
            );
            assert_eq!(
                (script.call_count(), started.elapsed()),
                (0, Duration::ZERO)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn raised_by_throttled_attempt_is_waited_once() {
            let (_, limiter) = paced(Duration::ZERO);
            let script = Script::new(vec![rate_limited(5)]);

            let result = run_raising(&script, &limiter, Duration::from_secs(5)).await;

            assert!(result.is_ok(), "{result:?}");
            assert_eq!(script.gaps(), vec![Duration::from_secs(5)]);
        }

        #[tokio::test(start_paused = true)]
        async fn long_one_raised_during_retry_ends_retries_at_once() {
            let (_, limiter) = paced(Duration::ZERO);
            let script = Script::new(vec![network()]);

            let result = run_raising(&script, &limiter, Duration::from_secs(90)).await;

            assert!(
                matches!(
                    result,
                    Err(TtsError::RateLimited {
                        retry_after_secs: 90
                    })
                ),
                "{result:?}"
            );
            assert_eq!(script.call_count(), 1);
        }
    }

    mod total_budget {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn last_attempt_gets_only_what_is_left() {
            let cfg = RetryConfig {
                total_budget: Duration::from_secs(25),
                ..RetryConfig::default()
            };
            let calls = Arc::new(Mutex::new(0_usize));
            let counted = Arc::clone(&calls);
            let started = Instant::now();

            let result = retry_synthesize(engine(), cfg, move || {
                let counted = Arc::clone(&counted);
                async move {
                    *counted.lock().unwrap() += 1;
                    tokio::time::sleep(Duration::from_secs(9)).await;
                    Err::<PcmBuffer, _>(TtsError::NetworkFailed("reset".into()))
                }
            })
            .await;

            assert!(
                matches!(result, Err(TtsError::Timeout { ms: 5_750 })),
                "{result:?}"
            );
            assert_eq!(*calls.lock().unwrap(), 3);
            assert_eq!(started.elapsed(), Duration::from_secs(25));
        }

        #[tokio::test(start_paused = true)]
        async fn empty_budget_fails_without_calling_engine() {
            let cfg = RetryConfig {
                total_budget: Duration::ZERO,
                ..RetryConfig::default()
            };
            let script = Script::new(vec![]);

            let result = run(&script, cfg).await;

            assert!(
                matches!(result, Err(TtsError::Timeout { ms: 0 })),
                "{result:?}"
            );
            assert_eq!(script.call_count(), 0);
        }
    }
}
