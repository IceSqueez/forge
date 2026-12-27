use forge_types::RecoverMutex;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EVENT_RATE_WINDOW: Duration = Duration::from_secs(60);

use time::OffsetDateTime;
use tokio::sync::broadcast;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use forge_platform_core::{
    BuiltinHealth, HealthDelta, HealthMetric, HealthMetricId, HealthStream, HealthText, HealthValue,
};

use crate::client::MidiClient;
use crate::vocabulary::messages;

pub(crate) const INPUT_PORTS_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_INPUT_PORTS);
pub(crate) const OUTPUT_PORTS_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_OUTPUT_PORTS);
pub(crate) const LAST_NOTE_ON_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_LAST_NOTE_ON);
pub(crate) const EVENTS_PER_MINUTE_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_EVENTS_PER_MINUTE);

pub(crate) type HealthTx = broadcast::Sender<HealthDelta>;

#[derive(Default)]
pub(crate) struct MidiHealthSnapshot {
    pub(crate) input_count: usize,
    pub(crate) output_count: usize,
    pub(crate) last_note_on_at: Option<OffsetDateTime>,
    pub(crate) event_timestamps: VecDeque<Instant>,
}

pub(crate) fn make_health_state() -> (HealthTx, Arc<Mutex<MidiHealthSnapshot>>) {
    let (tx, _) = broadcast::channel(forge_platform_core::HEALTH_CHANNEL_CAPACITY);
    (tx, Arc::new(Mutex::new(MidiHealthSnapshot::default())))
}

pub(crate) fn input_port_health_value(enabled: bool, input_count: usize) -> HealthValue {
    if enabled {
        HealthValue::Text {
            primary: HealthText::Count(input_count as u64),
            secondary: Some(messages::health_input_connected().into()),
        }
    } else {
        HealthValue::Text {
            primary: HealthText::Count(0),
            secondary: Some(messages::health_disabled().into()),
        }
    }
}

pub(crate) fn output_port_health_value(output_count: usize) -> HealthValue {
    HealthValue::Text {
        primary: HealthText::Count(output_count as u64),
        secondary: Some(messages::health_output_available().into()),
    }
}

pub(crate) fn last_note_health_value(at: Option<OffsetDateTime>) -> HealthValue {
    HealthValue::Text {
        primary: at.map_or_else(HealthText::placeholder, |at| {
            messages::health_note_time(at).into()
        }),
        secondary: None,
    }
}

pub(crate) fn events_per_minute_health_value(events: usize) -> HealthValue {
    HealthValue::Text {
        primary: HealthText::Count(events as u64),
        secondary: Some(messages::health_last_minute().into()),
    }
}

pub(crate) fn events_per_minute(timestamps: &mut VecDeque<Instant>) -> usize {
    let cutoff = Instant::now().checked_sub(EVENT_RATE_WINDOW);
    if let Some(cutoff) = cutoff {
        while timestamps.front().is_some_and(|t| *t < cutoff) {
            timestamps.pop_front();
        }
    }
    timestamps.len()
}

impl BuiltinHealth for MidiClient {
    fn metrics(&self) -> [HealthMetric; 4] {
        let mut snap = self.health_state().lock_recover();

        let input_value =
            input_port_health_value(self.enabled().load(Ordering::Relaxed), snap.input_count);
        let output_value = output_port_health_value(snap.output_count);
        let last_note_value = last_note_health_value(snap.last_note_on_at);
        let events_value =
            events_per_minute_health_value(events_per_minute(&mut snap.event_timestamps));

        [
            HealthMetric {
                id: INPUT_PORTS_METRIC,
                value: input_value,
            },
            HealthMetric {
                id: OUTPUT_PORTS_METRIC,
                value: output_value,
            },
            HealthMetric {
                id: LAST_NOTE_ON_METRIC,
                value: last_note_value,
            },
            HealthMetric {
                id: EVENTS_PER_MINUTE_METRIC,
                value: events_value,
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
    use forge_platform_core::BuiltinHealth;
    use rstest::rstest;

    use super::*;
    use crate::testing::stopped_client;

    mod metrics {
        use super::*;

        #[tokio::test]
        async fn ids_are_unique() {
            let ids: Vec<_> = stopped_client()
                .await
                .metrics()
                .into_iter()
                .map(|metric| metric.id)
                .collect();
            let unique: std::collections::HashSet<_> = ids.iter().collect();

            assert_eq!(unique.len(), ids.len());
        }

        #[tokio::test]
        async fn ids_are_catalogued() {
            let uncatalogued: Vec<_> = stopped_client()
                .await
                .metrics()
                .into_iter()
                .map(|metric| metric.id)
                .filter(|id| {
                    !crate::vocabulary::messages::MIDI_MESSAGES
                        .codes
                        .contains(id.label().code())
                })
                .collect();

            assert!(uncatalogued.is_empty(), "{uncatalogued:?}");
        }

        #[tokio::test]
        async fn input_port_slot_reads_disabled_when_input_is_off() {
            let c = stopped_client().await;
            c.health_state().lock_recover().input_count = 2;
            c.enabled().store(false, Ordering::Relaxed);

            let h: &dyn BuiltinHealth = &*c;
            let metrics = h.metrics();
            let input_metric = metrics
                .iter()
                .find(|metric| metric.id == INPUT_PORTS_METRIC)
                .unwrap();
            assert_eq!(input_metric.value, input_port_health_value(false, 2));
        }
    }

    mod input_port_value {
        use super::*;

        #[rstest]
        #[case::enabled_shows_count(true, 3, messages::health_input_connected())]
        #[case::disabled_masks_count(false, 0, messages::health_disabled())]
        fn shows_count_with_hint(
            #[case] enabled: bool,
            #[case] shown: u64,
            #[case] hint: forge_types::MessageRef,
        ) {
            assert_eq!(
                input_port_health_value(enabled, 3),
                HealthValue::Text {
                    primary: HealthText::Count(shown),
                    secondary: Some(hint.into()),
                }
            );
        }
    }

    mod last_note_tile {
        use super::*;

        #[test]
        fn shows_placeholder_before_first_note() {
            assert_eq!(
                last_note_health_value(None),
                HealthValue::Text {
                    primary: HealthText::placeholder(),
                    secondary: None,
                }
            );
        }

        #[test]
        fn shows_note_time_after_note() {
            let at = OffsetDateTime::UNIX_EPOCH;
            assert_eq!(
                last_note_health_value(Some(at)),
                HealthValue::Text {
                    primary: messages::health_note_time(at).into(),
                    secondary: None,
                }
            );
        }
    }
}
