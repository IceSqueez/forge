use std::sync::{Arc, Mutex};

use time::OffsetDateTime;
use tokio::sync::broadcast;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use forge_platform_core::{
    BuiltinHealth, HealthDelta, HealthMetric, HealthMetricId, HealthStream, HealthText, HealthValue,
};

use crate::backend::BackendTier;
use crate::client::HotkeyClient;
use crate::vocabulary::messages;

pub(crate) struct HealthHub {
    pub(crate) state: Arc<Mutex<HotkeyHealthSnapshot>>,
    pub(crate) tx: broadcast::Sender<HealthDelta>,
}

impl HealthHub {
    pub(crate) fn new() -> Self {
        let (tx, _) = broadcast::channel(forge_platform_core::HEALTH_CHANNEL_CAPACITY);
        Self {
            state: Arc::new(Mutex::new(HotkeyHealthSnapshot::default())),
            tx,
        }
    }
}

#[derive(Default)]
pub(crate) struct HotkeyHealthSnapshot {
    pub(crate) last_triggered_at: Option<OffsetDateTime>,
    pub(crate) last_triggered_combo: Option<String>,
    pub(crate) conflict_count: usize,
    pub(crate) last_synthesized_release_at: Option<OffsetDateTime>,
    pub(crate) backend_session_lost: Option<String>,
}

pub(crate) const REGISTERED_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_REGISTERED);
pub(crate) const LAST_TRIGGERED_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_LAST_TRIGGERED);
pub(crate) const CONFLICTS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_CONFLICTS);
#[cfg(target_os = "linux")]
pub(crate) const BACKEND_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_PORTAL);
#[cfg(not(target_os = "linux"))]
pub(crate) const BACKEND_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_BACKEND);

impl HotkeyHealthSnapshot {
    pub(crate) fn record_synthesized_release(&mut self) {
        self.last_synthesized_release_at = Some(OffsetDateTime::now_utc());
    }

    pub(crate) fn record_trigger(&mut self, combo: String) {
        self.last_triggered_at = Some(OffsetDateTime::now_utc());
        self.last_triggered_combo = Some(combo);
    }
}

pub(crate) fn registered_count_health_value(enabled: bool, count: usize) -> HealthValue {
    if enabled {
        HealthValue::Text {
            primary: HealthText::Count(count as u64),
            secondary: Some(messages::health_registered_hint().into()),
        }
    } else {
        HealthValue::Text {
            primary: HealthText::Count(0),
            secondary: Some(messages::health_disabled().into()),
        }
    }
}

fn last_triggered_text(last: Option<&(OffsetDateTime, String)>) -> HealthValue {
    let primary = match last {
        Some((at, combo)) => messages::health_last_triggered_at(*at, combo).into(),
        None => HealthText::placeholder(),
    };
    HealthValue::Text {
        primary,
        secondary: None,
    }
}

pub(crate) fn build_trigger_delta(snap: &HotkeyHealthSnapshot) -> HealthDelta {
    HealthDelta {
        metric: LAST_TRIGGERED_METRIC,
        new_value: last_triggered_text(
            snap.last_triggered_at
                .zip(snap.last_triggered_combo.clone())
                .as_ref(),
        ),
    }
}

impl BuiltinHealth for HotkeyClient {
    fn metrics(&self) -> [HealthMetric; 4] {
        let view = self.view();

        let registered_value = registered_count_health_value(view.enabled, view.registered_count());

        let conflicts_value = HealthValue::Text {
            primary: HealthText::Count(view.conflicts as u64),
            secondary: Some(messages::health_conflicts_hint().into()),
        };

        let portal_value =
            backend_health_value(self.backend_tier, view.backend_session_lost.as_deref());

        [
            HealthMetric {
                id: REGISTERED_METRIC,
                value: registered_value,
            },
            HealthMetric {
                id: LAST_TRIGGERED_METRIC,
                value: last_triggered_text(view.last_triggered.as_ref()),
            },
            HealthMetric {
                id: CONFLICTS_METRIC,
                value: conflicts_value,
            },
            HealthMetric {
                id: BACKEND_METRIC,
                value: portal_value,
            },
        ]
    }

    fn stream(&self) -> HealthStream {
        let rx = self.health.tx.subscribe();
        Box::pin(BroadcastStream::new(rx).filter_map(|r| r.ok()))
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn backend_health_value(tier: BackendTier, session_lost: Option<&str>) -> HealthValue {
    match (tier, session_lost) {
        (BackendTier::Native, Some(detail)) => HealthValue::Status {
            label: messages::health_portal_session_lost().into(),
            active: false,
            detail: Some(HealthText::Text(
                forge_types::VerbatimText::new(detail).into(),
            )),
        },
        (BackendTier::Native, None) => HealthValue::Status {
            label: messages::health_portal_active().into(),
            active: true,
            detail: None,
        },
        (BackendTier::Fallback, _) => HealthValue::Status {
            label: messages::health_portal_evdev_fallback().into(),
            active: false,
            detail: None,
        },
        (BackendTier::Unavailable, _) => HealthValue::Status {
            label: messages::health_portal_permission_denied().into(),
            active: false,
            detail: None,
        },
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn backend_health_value(tier: BackendTier, _session_lost: Option<&str>) -> HealthValue {
    match tier {
        BackendTier::Native => HealthValue::Status {
            label: messages::health_backend_active().into(),
            active: true,
            detail: None,
        },
        _ => HealthValue::Status {
            label: messages::health_backend_unavailable().into(),
            active: false,
            detail: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use forge_platform_core::BuiltinHealth;

    use super::*;
    use crate::backend::tests::MockPortalBackend;
    use crate::client::tests::{noop_publisher, start_supervised};
    use crate::combo::HotkeyCombo;

    fn metric_value(client: &HotkeyClient, id: &HealthMetricId) -> Option<HealthValue> {
        client
            .metrics()
            .into_iter()
            .find(|metric| &metric.id == id)
            .map(|metric| metric.value)
    }

    fn registered_metric(client: &HotkeyClient) -> Option<HealthValue> {
        metric_value(client, &REGISTERED_METRIC)
    }

    fn registered_count(count: u64) -> Option<HealthValue> {
        Some(HealthValue::Text {
            primary: HealthText::Count(count),
            secondary: Some(messages::health_registered_hint().into()),
        })
    }

    fn conflicts_metric(client: &HotkeyClient) -> Option<HealthValue> {
        metric_value(client, &CONFLICTS_METRIC)
    }

    fn conflicts(count: u64) -> Option<HealthValue> {
        Some(HealthValue::Text {
            primary: HealthText::Count(count),
            secondary: Some(messages::health_conflicts_hint().into()),
        })
    }

    async fn client_with_one_combo() -> (
        Arc<HotkeyClient>,
        tokio::sync::mpsc::Sender<crate::backend::HotkeyFiredEvent>,
    ) {
        let (backend, fired) = MockPortalBackend::new();
        let client = start_supervised(backend, noop_publisher());
        client
            .register(HotkeyCombo::parse("Ctrl+F1").unwrap())
            .await
            .unwrap();
        (client, fired)
    }

    mod metrics {
        use super::*;

        #[tokio::test]
        async fn ids_are_unique() {
            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());
            let ids: Vec<_> = client.metrics().into_iter().map(|m| m.id).collect();

            let unique: std::collections::HashSet<_> = ids.iter().collect();

            assert_eq!(unique.len(), ids.len());
        }

        #[tokio::test]
        async fn ids_are_catalogued() {
            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());

            for metric in client.metrics() {
                assert!(
                    crate::vocabulary::messages::HOTKEY_MESSAGES
                        .codes
                        .contains(metric.id.label().code()),
                    "{} is not catalogued",
                    metric.id
                );
            }
        }
    }

    mod health_deltas {
        use super::*;

        #[tokio::test]
        async fn target_declared_metrics() {
            use tokio_stream::StreamExt;

            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());
            let declared: Vec<_> = client
                .metrics()
                .into_iter()
                .map(|metric| metric.id)
                .collect();
            let mut stream = client.stream();
            let combo = HotkeyCombo::parse("Ctrl+F2").unwrap();
            let id = client.register(combo).await.unwrap();
            client.unregister(id).await.unwrap();
            client.disable().await.unwrap();

            let mut seen = Vec::new();
            for _ in 0..3 {
                seen.push(stream.next().await.unwrap().metric);
            }
            seen.push(build_trigger_delta(&HotkeyHealthSnapshot::default()).metric);

            for id in &seen {
                assert!(declared.contains(id), "undeclared {id}");
            }
        }
    }

    mod registered_tile {
        use super::*;

        #[tokio::test]
        async fn counts_registered_combos() {
            let (client, _fired) = client_with_one_combo().await;

            assert_eq!(registered_metric(&client), registered_count(1));
        }

        #[tokio::test]
        async fn masks_count_while_engine_is_disabled() {
            let (client, _fired) = client_with_one_combo().await;

            client.disable().await.unwrap();

            assert_eq!(
                registered_metric(&client),
                Some(HealthValue::Text {
                    primary: HealthText::Count(0),
                    secondary: Some(messages::health_disabled().into()),
                })
            );
        }

        #[tokio::test]
        async fn counts_again_after_re_enable() {
            let (client, _fired) = client_with_one_combo().await;
            client.disable().await.unwrap();

            client.enable().await.unwrap();

            assert_eq!(registered_metric(&client), registered_count(1));
        }
    }

    mod conflicts_tile {
        use super::*;

        #[tokio::test]
        async fn counts_combo_refused_at_enable() {
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client = start_supervised(backend, noop_publisher());
            client
                .register(HotkeyCombo::parse("Alt+X").unwrap())
                .await
                .unwrap();
            assert_eq!(conflicts_metric(&client), conflicts(0));

            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());
            client.enable().await.unwrap();

            assert_eq!(conflicts_metric(&client), conflicts(1));
        }

        #[tokio::test]
        async fn counts_re_registration_of_held_combo() {
            let (client, _fired) = client_with_one_combo().await;

            client
                .register(HotkeyCombo::parse("Ctrl+F1").unwrap())
                .await
                .unwrap_err();

            assert_eq!(conflicts_metric(&client), conflicts(1));
        }

        #[tokio::test]
        async fn re_registration_of_held_combo_grabs_nothing_more() {
            let (backend, _tx) = MockPortalBackend::new();
            let os_registered = Arc::clone(&backend.registered);
            let client = start_supervised(backend, noop_publisher());
            let combo = HotkeyCombo::parse("Ctrl+F1").unwrap();
            client.register(combo.clone()).await.unwrap();

            client.register(combo).await.unwrap_err();

            assert_eq!(os_registered.lock().unwrap().len(), 1);
        }
    }

    mod last_triggered_tile {
        use super::*;

        #[test]
        fn shows_instant_with_verbatim_combo() {
            let mut snap = HotkeyHealthSnapshot::default();
            snap.record_trigger("Ctrl+A".to_owned());
            let at = snap.last_triggered_at.unwrap();

            let delta = build_trigger_delta(&snap);

            assert_eq!(delta.metric, LAST_TRIGGERED_METRIC);
            assert_eq!(
                delta.new_value,
                HealthValue::Text {
                    primary: messages::health_last_triggered_at(at, "Ctrl+A").into(),
                    secondary: None,
                }
            );
        }

        #[test]
        fn shows_placeholder_before_any_trigger() {
            assert_eq!(
                build_trigger_delta(&HotkeyHealthSnapshot::default()).new_value,
                HealthValue::Text {
                    primary: HealthText::placeholder(),
                    secondary: None,
                }
            );
        }
    }

    #[cfg(target_os = "linux")]
    mod backend_tile {
        use rstest::rstest;

        use super::*;

        const LOST: &str = "bind failed";

        fn lost_detail() -> Option<HealthText> {
            Some(HealthText::Text(
                forge_types::VerbatimText::new(LOST).into(),
            ))
        }

        #[rstest]
        #[case::native_active(
            BackendTier::Native,
            None,
            messages::health_portal_active(),
            true,
            None
        )]
        #[case::native_session_lost(
            BackendTier::Native,
            Some(LOST),
            messages::health_portal_session_lost(),
            false,
            lost_detail()
        )]
        #[case::fallback(
            BackendTier::Fallback,
            None,
            messages::health_portal_evdev_fallback(),
            false,
            None
        )]
        #[case::fallback_session_lost(
            BackendTier::Fallback,
            Some(LOST),
            messages::health_portal_evdev_fallback(),
            false,
            None
        )]
        #[case::unavailable(
            BackendTier::Unavailable,
            None,
            messages::health_portal_permission_denied(),
            false,
            None
        )]
        fn names_backend_condition(
            #[case] tier: BackendTier,
            #[case] session_lost: Option<&str>,
            #[case] label: forge_types::MessageRef,
            #[case] active: bool,
            #[case] detail: Option<HealthText>,
        ) {
            assert_eq!(
                backend_health_value(tier, session_lost),
                HealthValue::Status {
                    label: label.into(),
                    active,
                    detail,
                }
            );
        }
    }

    #[cfg(not(target_os = "linux"))]
    mod backend_tile {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::native_active(BackendTier::Native, messages::health_backend_active(), true)]
        #[case::fallback_unavailable(
            BackendTier::Fallback,
            messages::health_backend_unavailable(),
            false
        )]
        #[case::unavailable(
            BackendTier::Unavailable,
            messages::health_backend_unavailable(),
            false
        )]
        fn is_active_only_for_started_backend(
            #[case] tier: BackendTier,
            #[case] label: forge_types::MessageRef,
            #[case] active: bool,
        ) {
            assert_eq!(
                backend_health_value(tier, None),
                HealthValue::Status {
                    label: label.into(),
                    active,
                    detail: None,
                }
            );
        }
    }
}
