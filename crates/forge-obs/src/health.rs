use forge_types::RecoverRwLock;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use tokio::sync::broadcast;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use forge_platform_core::{
    BuiltinHealth, HealthDelta, HealthMetric, HealthMetricId, HealthStream, HealthText, HealthValue,
};

use crate::client::ObsClient;
use crate::stream_output::ObsStreamStats;
use crate::vocabulary::messages;

pub(crate) const STREAM_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_STREAM);
pub(crate) const RECORDING_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_RECORDING);
pub(crate) const CPU_FPS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_CPU_FPS);
const PERCENT_SCALE: f64 = 100.0;

pub(crate) const DROPPED_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_DROPPED_FRAMES);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FrameCounterSample {
    pub(crate) skipped: u32,
    pub(crate) total: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StreamByteSample {
    pub(crate) bytes: u64,
    pub(crate) at: Duration,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct HealthSnapshot {
    pub(crate) stream_active: bool,
    pub(crate) stream_duration: Option<Duration>,
    pub(crate) stream_byte_sample: Option<StreamByteSample>,
    pub(crate) bitrate_kbps: Option<u32>,
    pub(crate) record_active: bool,
    pub(crate) record_paused: bool,
    pub(crate) record_duration: Option<Duration>,
    pub(crate) cpu_percent: f64,
    pub(crate) fps: f64,
    pub(crate) render_lag: bool,
    pub(crate) dropped_frames: u64,
    pub(crate) total_frames: u64,
    pub(crate) render_frame_sample: Option<FrameCounterSample>,
    pub(crate) output_frame_sample: Option<FrameCounterSample>,
}

impl HealthSnapshot {
    pub(crate) fn stream_stats(&self) -> ObsStreamStats {
        ObsStreamStats {
            stream_active: self.stream_active,
            stream_duration: self.stream_duration,
            bitrate_kbps: self.bitrate_kbps,
            dropped_frames: self.dropped_frames,
            total_frames: self.total_frames,
            fps: self.fps,
            cpu_percent: self.cpu_percent,
        }
    }
}

pub(crate) fn make_health_channel() -> (broadcast::Sender<HealthDelta>, Arc<RwLock<HealthSnapshot>>)
{
    let (tx, _) = broadcast::channel(forge_platform_core::HEALTH_CHANNEL_CAPACITY);
    (tx, Arc::new(RwLock::new(HealthSnapshot::default())))
}

pub(crate) fn format_duration_hm(d: Duration) -> String {
    let total_minutes = d.as_secs() / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

pub(crate) fn delta(metric: HealthMetricId, snapshot: &HealthSnapshot) -> HealthDelta {
    let new_value = if metric == STREAM_METRIC {
        stream_value(snapshot)
    } else if metric == RECORDING_METRIC {
        record_value(snapshot)
    } else if metric == CPU_FPS_METRIC {
        cpu_fps_value(snapshot)
    } else {
        dropped_value(snapshot)
    };
    HealthDelta { metric, new_value }
}

fn duration_detail(duration: Option<Duration>) -> HealthText {
    duration.map_or_else(HealthText::placeholder, HealthText::Span)
}

fn stream_value(snapshot: &HealthSnapshot) -> HealthValue {
    let label = if snapshot.stream_active {
        messages::health_live()
    } else {
        messages::health_off()
    };
    HealthValue::Status {
        label: label.into(),
        active: snapshot.stream_active,
        detail: Some(duration_detail(snapshot.stream_duration)),
    }
}

fn record_value(snapshot: &HealthSnapshot) -> HealthValue {
    let label = if !snapshot.record_active {
        messages::health_off()
    } else if snapshot.record_paused {
        messages::health_paused()
    } else {
        messages::health_active()
    };
    HealthValue::Status {
        label: label.into(),
        active: snapshot.record_active,
        detail: Some(duration_detail(snapshot.record_duration)),
    }
}

fn cpu_fps_value(snapshot: &HealthSnapshot) -> HealthValue {
    let lag = if snapshot.render_lag {
        messages::health_lagging()
    } else {
        messages::health_smooth()
    };
    HealthValue::Text {
        primary: messages::health_cpu_fps_value(snapshot.cpu_percent, snapshot.fps).into(),
        secondary: Some(lag.into()),
    }
}

fn dropped_value(snapshot: &HealthSnapshot) -> HealthValue {
    let percent = if snapshot.total_frames > 0 {
        snapshot.dropped_frames as f64 / snapshot.total_frames as f64 * PERCENT_SCALE
    } else {
        0.0
    };
    HealthValue::Text {
        primary: messages::health_dropped_count(snapshot.dropped_frames).into(),
        secondary: Some(messages::health_dropped_share(percent).into()),
    }
}

impl BuiltinHealth for ObsClient {
    fn metrics(&self) -> [HealthMetric; 4] {
        let snap = self.health_state.read_recover().clone();

        [
            HealthMetric {
                id: STREAM_METRIC,
                value: stream_value(&snap),
            },
            HealthMetric {
                id: RECORDING_METRIC,
                value: record_value(&snap),
            },
            HealthMetric {
                id: CPU_FPS_METRIC,
                value: cpu_fps_value(&snap),
            },
            HealthMetric {
                id: DROPPED_METRIC,
                value: dropped_value(&snap),
            },
        ]
    }

    fn stream(&self) -> HealthStream {
        let rx = self.health_tx.subscribe();
        Box::pin(BroadcastStream::new(rx).filter_map(|r| r.ok()))
    }
}

#[cfg(test)]
mod tests {
    use forge_platform_core::BuiltinHealth;
    use forge_types::MessageRef;
    use rstest::rstest;

    use super::*;
    use crate::client::ObsClient;

    fn status(label: MessageRef, active: bool, detail: HealthText) -> HealthValue {
        HealthValue::Status {
            label: label.into(),
            active,
            detail: Some(detail),
        }
    }

    fn text(primary: MessageRef, secondary: MessageRef) -> HealthValue {
        HealthValue::Text {
            primary: primary.into(),
            secondary: Some(secondary.into()),
        }
    }

    const SPAN: Duration = Duration::from_secs(3_720);

    #[rstest]
    #[case::zero(0, "0m")]
    #[case::under_minute(59, "0m")]
    #[case::one_minute(60, "1m")]
    #[case::under_hour(3_599, "59m")]
    #[case::one_hour(3_600, "1h 0m")]
    #[case::hour_and_minute(3_661, "1h 1m")]
    #[case::over_day(90_000, "25h 0m")]
    fn format_duration_hm_formats_span(#[case] secs: u64, #[case] expected: &str) {
        assert_eq!(format_duration_hm(Duration::from_secs(secs)), expected);
    }

    mod stream_tile {
        use super::*;

        #[test]
        fn reads_live_with_span_when_streaming() {
            let snapshot = HealthSnapshot {
                stream_active: true,
                stream_duration: Some(SPAN),
                ..HealthSnapshot::default()
            };

            assert_eq!(
                delta(STREAM_METRIC, &snapshot).new_value,
                status(messages::health_live(), true, HealthText::Span(SPAN))
            );
        }

        #[test]
        fn reads_off_with_placeholder_when_idle() {
            assert_eq!(
                delta(STREAM_METRIC, &HealthSnapshot::default()).new_value,
                status(messages::health_off(), false, HealthText::placeholder())
            );
        }
    }

    mod recording_tile {
        use super::*;

        #[rstest]
        #[case::active(true, false, messages::health_active())]
        #[case::paused(true, true, messages::health_paused())]
        #[case::stopped(false, false, messages::health_off())]
        #[case::stopped_while_paused(false, true, messages::health_off())]
        fn labels_recording_state(
            #[case] active: bool,
            #[case] paused: bool,
            #[case] label: MessageRef,
        ) {
            let snapshot = HealthSnapshot {
                record_active: active,
                record_paused: paused,
                record_duration: Some(SPAN),
                ..HealthSnapshot::default()
            };

            assert_eq!(
                delta(RECORDING_METRIC, &snapshot).new_value,
                status(label, active, HealthText::Span(SPAN))
            );
        }
    }

    mod cpu_fps_tile {
        use super::*;

        #[rstest]
        #[case::lagging(true, messages::health_lagging())]
        #[case::smooth(false, messages::health_smooth())]
        fn carries_figures_with_render_lag_word(
            #[case] render_lag: bool,
            #[case] word: MessageRef,
        ) {
            let snapshot = HealthSnapshot {
                cpu_percent: 12.34,
                fps: 59.94,
                render_lag,
                ..HealthSnapshot::default()
            };

            assert_eq!(
                delta(CPU_FPS_METRIC, &snapshot).new_value,
                text(messages::health_cpu_fps_value(12.34, 59.94), word),
            );
        }
    }

    mod dropped_tile {
        use super::*;

        #[rstest]
        #[case::partial(3, 1_000, 0.3)]
        #[case::no_frames(0, 0, 0.0)]
        #[case::all_dropped(7, 7, 100.0)]
        fn shares_dropped_count_against_total(
            #[case] dropped_frames: u64,
            #[case] total_frames: u64,
            #[case] percent: f64,
        ) {
            let snapshot = HealthSnapshot {
                dropped_frames,
                total_frames,
                ..HealthSnapshot::default()
            };

            assert_eq!(
                delta(DROPPED_METRIC, &snapshot).new_value,
                text(
                    messages::health_dropped_count(dropped_frames),
                    messages::health_dropped_share(percent),
                ),
            );
        }
    }

    #[test]
    fn metrics_have_unique_ids() {
        let metrics = ObsClient::new_for_test("localhost:4455".to_owned()).metrics();

        let ids: std::collections::HashSet<_> = metrics.iter().map(|metric| &metric.id).collect();

        assert_eq!(ids.len(), metrics.len());
    }
}
