use forge_types::RecoverMutex;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::broadcast;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use forge_platform_core::{
    BuiltinHealth, HealthDelta, HealthMetric, HealthMetricId, HealthStream, HealthText, HealthValue,
};

use crate::client::DiscordClient;
use crate::vocabulary::messages;

const LATENCY_WINDOW: usize = 20;
const ERROR_WINDOW: Duration = Duration::from_secs(3600);

pub(crate) const LATENCY_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_WEBHOOK_LATENCY);
pub(crate) const RATE_LIMIT_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_RATE_LIMIT);
pub(crate) const LAST_SEND_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_LAST_SEND);
pub(crate) const ERRORS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_ERRORS);

#[derive(Default)]
pub(crate) struct DiscordHealthSnapshot {
    latencies_ms: VecDeque<u64>,
    rate_limit_remaining: u64,
    rate_limit_total: u64,
    rate_limit_reset_hint: Option<Duration>,
    last_send_ok: Option<bool>,
    error_timestamps: VecDeque<Instant>,
}

pub(crate) fn make_health_state() -> (
    broadcast::Sender<HealthDelta>,
    Arc<Mutex<DiscordHealthSnapshot>>,
) {
    let (tx, _) = broadcast::channel(forge_platform_core::HEALTH_CHANNEL_CAPACITY);
    (tx, Arc::new(Mutex::new(DiscordHealthSnapshot::default())))
}

pub(crate) fn update_on_send(
    snap: &mut DiscordHealthSnapshot,
    latency_ms: u64,
    ok: bool,
    rate_remaining: u64,
    rate_total: u64,
    rate_reset_hint: Option<Duration>,
) -> Vec<HealthDelta> {
    let mut deltas = Vec::new();

    snap.latencies_ms.push_back(latency_ms);
    if snap.latencies_ms.len() > LATENCY_WINDOW {
        snap.latencies_ms.pop_front();
    }

    deltas.push(HealthDelta {
        metric: LATENCY_METRIC,
        new_value: latency_value(&snap.latencies_ms),
    });

    let prev_remaining = snap.rate_limit_remaining;
    let prev_total = snap.rate_limit_total;
    snap.rate_limit_remaining = rate_remaining;
    snap.rate_limit_total = rate_total;
    snap.rate_limit_reset_hint = rate_reset_hint;
    if prev_remaining != rate_remaining || prev_total != rate_total {
        deltas.push(HealthDelta {
            metric: RATE_LIMIT_METRIC,
            new_value: budget_value(rate_remaining, rate_total, rate_reset_hint),
        });
    }

    let prev_ok = snap.last_send_ok;
    snap.last_send_ok = Some(ok);
    if prev_ok != Some(ok) {
        deltas.push(HealthDelta {
            metric: LAST_SEND_METRIC,
            new_value: last_send_value(Some(ok)),
        });
    }

    if !ok {
        snap.error_timestamps.push_back(Instant::now());
    }
    let count = age_out_errors(&mut snap.error_timestamps);
    deltas.push(HealthDelta {
        metric: ERRORS_METRIC,
        new_value: errors_value(count),
    });

    deltas
}

fn latency_value(latencies_ms: &VecDeque<u64>) -> HealthValue {
    match compute_p50(latencies_ms) {
        Some(p50) => HealthValue::Text {
            primary: messages::health_latency_millis(p50).into(),
            secondary: Some(messages::health_latency_samples(latencies_ms.len()).into()),
        },
        None => HealthValue::Text {
            primary: HealthText::placeholder(),
            secondary: None,
        },
    }
}

fn budget_value(remaining: u64, total: u64, reset_hint: Option<Duration>) -> HealthValue {
    HealthValue::Ratio {
        used: total.saturating_sub(remaining),
        total,
        reset_hint: reset_hint.map(|span| messages::health_reset_in(span).into()),
    }
}

fn last_send_value(last_send_ok: Option<bool>) -> HealthValue {
    HealthValue::Status {
        label: messages::health_send(last_send_ok).into(),
        active: last_send_ok == Some(true),
        detail: None,
    }
}

fn errors_value(count: usize) -> HealthValue {
    HealthValue::Text {
        primary: HealthText::Count(count as u64),
        secondary: Some(messages::health_errors_window().into()),
    }
}

pub(crate) fn record_unsent_failure(snap: &mut DiscordHealthSnapshot) -> Vec<HealthDelta> {
    let mut deltas = Vec::new();

    let prev_ok = snap.last_send_ok;
    snap.last_send_ok = Some(false);
    if prev_ok != Some(false) {
        deltas.push(HealthDelta {
            metric: LAST_SEND_METRIC,
            new_value: last_send_value(Some(false)),
        });
    }

    snap.error_timestamps.push_back(Instant::now());
    let count = age_out_errors(&mut snap.error_timestamps);
    deltas.push(HealthDelta {
        metric: ERRORS_METRIC,
        new_value: errors_value(count),
    });

    deltas
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DiscordSendHealth {
    pub latency_p50_ms: Option<u64>,
    pub latency_samples: usize,
    pub rate_limit_used: u64,
    pub rate_limit_total: u64,
    pub last_send_ok: Option<bool>,
    pub errors_last_hour: usize,
}

impl DiscordClient {
    pub fn send_health(&self) -> DiscordSendHealth {
        let mut snap = self.health_state().lock_recover();
        DiscordSendHealth {
            latency_p50_ms: compute_p50(&snap.latencies_ms),
            latency_samples: snap.latencies_ms.len(),
            rate_limit_used: snap
                .rate_limit_total
                .saturating_sub(snap.rate_limit_remaining),
            rate_limit_total: snap.rate_limit_total,
            last_send_ok: snap.last_send_ok,
            errors_last_hour: age_out_errors(&mut snap.error_timestamps),
        }
    }
}

fn age_out_errors(timestamps: &mut VecDeque<Instant>) -> usize {
    if let Some(cutoff) = Instant::now().checked_sub(ERROR_WINDOW) {
        while timestamps.front().is_some_and(|t| *t < cutoff) {
            timestamps.pop_front();
        }
    }
    timestamps.len()
}

fn compute_p50(latencies: &VecDeque<u64>) -> Option<u64> {
    if latencies.is_empty() {
        return None;
    }
    let mut sorted: Vec<u64> = latencies.iter().copied().collect();
    sorted.sort_unstable();
    Some(sorted[sorted.len() / 2])
}

impl BuiltinHealth for DiscordClient {
    fn metrics(&self) -> [HealthMetric; 4] {
        let mut snap = self.health_state().lock_recover();

        let latency = latency_value(&snap.latencies_ms);
        let budget = budget_value(
            snap.rate_limit_remaining,
            snap.rate_limit_total,
            snap.rate_limit_reset_hint,
        );
        let last_send = last_send_value(snap.last_send_ok);
        let errors = errors_value(age_out_errors(&mut snap.error_timestamps));

        [
            HealthMetric {
                id: LATENCY_METRIC,
                value: latency,
            },
            HealthMetric {
                id: RATE_LIMIT_METRIC,
                value: budget,
            },
            HealthMetric {
                id: LAST_SEND_METRIC,
                value: last_send,
            },
            HealthMetric {
                id: ERRORS_METRIC,
                value: errors,
            },
        ]
    }

    fn stream(&self) -> HealthStream {
        let rx = self.health_tx().subscribe();
        Box::pin(BroadcastStream::new(rx).filter_map(|r| r.ok()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::DiscordClient;
    use forge_storage::test_support::MemoryCredentials;

    fn record(client: &DiscordClient, latency_ms: u64, ok: bool, remaining: u64, total: u64) {
        let mut snap = client.health_state().lock().unwrap();
        update_on_send(&mut snap, latency_ms, ok, remaining, total, None);
    }

    fn value_of(deltas: &[HealthDelta], metric: HealthMetricId) -> HealthValue {
        deltas
            .iter()
            .find(|delta| delta.metric == metric)
            .unwrap_or_else(|| panic!("no delta for {metric}"))
            .new_value
            .clone()
    }

    fn fresh_client() -> Arc<DiscordClient> {
        DiscordClient::new_for_test(Arc::new(MemoryCredentials::default()))
    }

    mod update_on_send {
        use rstest::rstest;

        use super::*;

        #[test]
        fn emits_latency_with_last_send_deltas() {
            let (_tx, snap) = make_health_state();

            let deltas = update_on_send(&mut snap.lock().unwrap(), 50, true, 4, 5, None);

            assert_eq!(
                (
                    deltas.iter().any(|d| d.metric == LATENCY_METRIC),
                    deltas.iter().any(|d| d.metric == LAST_SEND_METRIC)
                ),
                (true, true)
            );
        }

        #[test]
        fn deltas_target_declared_metrics() {
            let declared: Vec<_> = fresh_client()
                .metrics()
                .into_iter()
                .map(|metric| metric.id)
                .collect();
            let mut snap = DiscordHealthSnapshot::default();

            let mut deltas = update_on_send(&mut snap, 10, true, 4, 5, None);
            deltas.extend(update_on_send(
                &mut snap,
                20,
                false,
                3,
                5,
                Some(Duration::from_secs(9)),
            ));
            deltas.extend(record_unsent_failure(&mut DiscordHealthSnapshot::default()));

            let undeclared: Vec<HealthMetricId> = deltas
                .iter()
                .map(|delta| delta.metric.clone())
                .filter(|metric| !declared.contains(metric))
                .collect();
            assert_eq!(undeclared, Vec::<HealthMetricId>::new());
        }

        #[test]
        fn rate_limit_delta_carries_reset_hint_as_span() {
            let (_tx, snap) = make_health_state();
            let span = Duration::from_secs(12);

            let deltas = update_on_send(&mut snap.lock().unwrap(), 10, true, 3, 5, Some(span));

            assert_eq!(
                value_of(&deltas, RATE_LIMIT_METRIC),
                HealthValue::Ratio {
                    used: 2,
                    total: 5,
                    reset_hint: Some(messages::health_reset_in(span).into()),
                }
            );
        }

        #[rstest]
        #[case::success(true, 0)]
        #[case::failure(false, 1)]
        fn records_error_timestamp_only_on_failure(#[case] ok: bool, #[case] expected: usize) {
            let (_tx, snap) = make_health_state();
            let mut snap = snap.lock().unwrap();

            update_on_send(&mut snap, 10, ok, 4, 5, None);

            assert_eq!(snap.error_timestamps.len(), expected);
        }
    }

    mod metrics {
        use super::*;

        #[test]
        fn ids_are_unique() {
            let ids: Vec<HealthMetricId> = fresh_client()
                .metrics()
                .into_iter()
                .map(|metric| metric.id)
                .collect();
            let unique: std::collections::HashSet<_> = ids.iter().collect();

            assert_eq!(unique.len(), ids.len());
        }
    }

    mod latency_tile {
        use super::*;

        #[test]
        fn shows_placeholder_without_samples() {
            assert_eq!(
                latency_value(&VecDeque::new()),
                HealthValue::Text {
                    primary: HealthText::placeholder(),
                    secondary: None,
                }
            );
        }

        #[test]
        fn shows_p50_with_sample_count() {
            let samples = VecDeque::from([10, 30, 20]);

            assert_eq!(
                latency_value(&samples),
                HealthValue::Text {
                    primary: messages::health_latency_millis(20).into(),
                    secondary: Some(messages::health_latency_samples(3).into()),
                }
            );
        }
    }

    mod last_send_tile {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::never_sent(None, false)]
        #[case::failed(Some(false), false)]
        #[case::succeeded(Some(true), true)]
        fn lights_only_after_success(#[case] last_send_ok: Option<bool>, #[case] active: bool) {
            assert_eq!(
                last_send_value(last_send_ok),
                HealthValue::Status {
                    label: messages::health_send(last_send_ok).into(),
                    active,
                    detail: None,
                }
            );
        }
    }

    mod record_unsent_failure {
        use super::*;

        #[test]
        fn marks_last_send_failed() {
            let deltas = record_unsent_failure(&mut DiscordHealthSnapshot::default());

            assert_eq!(
                value_of(&deltas, LAST_SEND_METRIC),
                last_send_value(Some(false))
            );
        }

        #[test]
        fn counts_one_error() {
            let deltas = record_unsent_failure(&mut DiscordHealthSnapshot::default());

            assert_eq!(value_of(&deltas, ERRORS_METRIC), errors_value(1));
        }
    }

    mod compute_p50 {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::empty_is_none(vec![], None)]
        #[case::single_sample(vec![42], Some(42))]
        #[case::odd_count_takes_middle(vec![10, 30, 20, 50, 40], Some(30))]
        #[case::even_count_takes_upper_middle(vec![40, 10, 30, 20], Some(30))]
        fn returns_upper_median(#[case] samples: Vec<u64>, #[case] expected: Option<u64>) {
            let queue: VecDeque<u64> = samples.into_iter().collect();

            assert_eq!(compute_p50(&queue), expected);
        }
    }

    mod send_health {
        use super::*;

        #[test]
        fn is_empty_before_any_send() {
            let health = fresh_client().send_health();

            assert_eq!(
                (
                    health.latency_p50_ms,
                    health.latency_samples,
                    health.last_send_ok,
                    health.errors_last_hour
                ),
                (None, 0, None, 0)
            );
        }

        #[test]
        fn reflects_recorded_sends() {
            let client = fresh_client();
            record(&client, 10, true, 4, 5);
            record(&client, 90, true, 3, 5);
            record(&client, 50, false, 2, 5);

            let health = client.send_health();

            assert_eq!(
                (
                    health.latency_p50_ms,
                    health.latency_samples,
                    health.rate_limit_used,
                    health.rate_limit_total,
                    health.last_send_ok,
                    health.errors_last_hour
                ),
                (Some(50), 3, 3, 5, Some(false), 1)
            );
        }

        #[test]
        fn rate_limit_used_is_zero_when_remaining_exceeds_total() {
            let client = fresh_client();
            record(&client, 10, true, 9, 5);

            assert_eq!(client.send_health().rate_limit_used, 0);
        }
    }
}
