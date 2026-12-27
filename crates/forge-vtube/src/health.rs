use forge_types::{RecoverRwLock, VerbatimText};
use std::sync::{Arc, RwLock};

use tokio::sync::broadcast;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use forge_platform_core::{
    BuiltinHealth, HealthDelta, HealthMetric, HealthMetricId, HealthStream, HealthText, HealthValue,
};

use crate::client::VTubeClient;
use crate::vocabulary::messages;
use crate::vts::event::VtsEvent;

#[derive(Debug, Clone, Default)]
pub(crate) struct HealthSnapshot {
    pub(crate) model_name: String,
    pub(crate) model_loaded: bool,
    tracking_active: bool,
}

pub(crate) fn make_health_channel() -> (broadcast::Sender<HealthDelta>, Arc<RwLock<HealthSnapshot>>)
{
    let (tx, _) = broadcast::channel(forge_platform_core::HEALTH_CHANNEL_CAPACITY);
    (tx, Arc::new(RwLock::new(HealthSnapshot::default())))
}

pub(crate) const MODEL_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_MODEL);
pub(crate) const EXPRESSIONS_METRIC: HealthMetricId =
    HealthMetricId::new(messages::HEALTH_EXPRESSIONS);
pub(crate) const ITEMS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_ITEMS);
pub(crate) const TRACKING_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_TRACKING);

pub(crate) fn update_from_event(
    event: &VtsEvent,
    snap: &Arc<RwLock<HealthSnapshot>>,
    tx: &broadcast::Sender<HealthDelta>,
) {
    match event {
        VtsEvent::TrackingStatusChanged { face_found, .. } => {
            apply_tracking(*face_found, snap, tx);
        }
        VtsEvent::ModelLoaded {
            loaded, model_name, ..
        } => {
            apply_model(*loaded, model_name, None, snap, tx);
        }
        _ => {}
    }
}

pub(crate) fn apply_tracking(
    face_found: bool,
    snap: &Arc<RwLock<HealthSnapshot>>,
    tx: &broadcast::Sender<HealthDelta>,
) {
    let mut changed = false;
    {
        let mut s = snap.write_recover();
        if s.tracking_active != face_found {
            s.tracking_active = face_found;
            changed = true;
        }
    }
    if changed {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "having no subscribers is a normal state"
        )]
        let _ = tx.send(HealthDelta {
            metric: TRACKING_METRIC,
            new_value: tracking_value(face_found),
        });
    }
}

pub(crate) fn apply_model(
    loaded: bool,
    name: &str,
    param_count: Option<u64>,
    snap: &Arc<RwLock<HealthSnapshot>>,
    tx: &broadcast::Sender<HealthDelta>,
) {
    let new_name = if loaded {
        name.to_owned()
    } else {
        String::new()
    };
    let mut changed = false;
    {
        let mut s = snap.write_recover();
        if s.model_loaded != loaded || s.model_name != new_name {
            s.model_loaded = loaded;
            s.model_name = new_name.clone();
            changed = true;
        }
    }
    if changed {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "having no subscribers is a normal state"
        )]
        let _ = tx.send(HealthDelta {
            metric: MODEL_METRIC,
            new_value: model_value(&new_name, param_count),
        });
    }
}

pub(crate) fn clear_session_state(
    snap: &Arc<RwLock<HealthSnapshot>>,
    tx: &broadcast::Sender<HealthDelta>,
) {
    apply_model(false, "", None, snap, tx);
    apply_tracking(false, snap, tx);
}

pub(crate) fn model_value(name: &str, param_count: Option<u64>) -> HealthValue {
    if name.is_empty() {
        HealthValue::Text {
            primary: HealthText::placeholder(),
            secondary: Some(messages::health_model_not_loaded().into()),
        }
    } else {
        HealthValue::Text {
            primary: HealthText::Text(VerbatimText::new(name).into()),
            secondary: param_count.map(|n| messages::health_model_parameters(n).into()),
        }
    }
}

pub(crate) fn expressions_value(count: usize) -> HealthValue {
    HealthValue::Text {
        primary: HealthText::Count(count as u64),
        secondary: Some(messages::health_expressions_hint().into()),
    }
}

pub(crate) fn items_value(count: u64) -> HealthValue {
    HealthValue::Text {
        primary: HealthText::Count(count),
        secondary: Some(messages::health_items_hint().into()),
    }
}

fn tracking_value(face_found: bool) -> HealthValue {
    HealthValue::Status {
        label: messages::health_tracking(face_found).into(),
        active: face_found,
        detail: None,
    }
}

impl BuiltinHealth for VTubeClient {
    fn metrics(&self) -> [HealthMetric; 4] {
        let snap = self.health.state.read_recover().clone();
        let content = self.content.state.read_recover().clone();

        let model_name = if snap.model_loaded {
            snap.model_name.as_str()
        } else {
            ""
        };

        [
            HealthMetric {
                id: MODEL_METRIC,
                value: model_value(model_name, content.current_model_param_count.map(u64::from)),
            },
            HealthMetric {
                id: EXPRESSIONS_METRIC,
                value: expressions_value(content.expressions.len()),
            },
            HealthMetric {
                id: ITEMS_METRIC,
                value: items_value(content.item_count.map_or(0, u64::from)),
            },
            HealthMetric {
                id: TRACKING_METRIC,
                value: tracking_value(snap.tracking_active),
            },
        ]
    }

    fn stream(&self) -> HealthStream {
        let rx = self.health.tx.subscribe();
        Box::pin(BroadcastStream::new(rx).filter_map(|r| r.ok()))
    }
}

#[cfg(test)]
mod tests {
    use forge_types::RecoverRwLock;

    use forge_platform_core::{BuiltinHealth, HealthValue};
    use rstest::rstest;

    use super::*;
    use crate::client::VTubeClient;
    use crate::content::ExpressionItem;

    fn model_name(name: &str) -> HealthText {
        HealthText::Text(VerbatimText::new(name).into())
    }

    fn no_model() -> HealthValue {
        HealthValue::Text {
            primary: HealthText::placeholder(),
            secondary: Some(messages::health_model_not_loaded().into()),
        }
    }

    fn model_loaded(model_name: &str) -> VtsEvent {
        VtsEvent::ModelLoaded {
            loaded: true,
            model_id: "m1".to_owned(),
            model_name: model_name.to_owned(),
        }
    }

    fn tracking(face_found: bool) -> VtsEvent {
        VtsEvent::TrackingStatusChanged {
            face_found,
            left_hand_found: false,
            right_hand_found: false,
        }
    }

    fn expression_item() -> ExpressionItem {
        ExpressionItem {
            name: "Blush".to_owned(),
            file: "blush.exp3.json".to_owned(),
            active: false,
        }
    }

    fn metric_value(metrics: &[HealthMetric], id: &HealthMetricId) -> HealthValue {
        metrics
            .iter()
            .find(|m| &m.id == id)
            .unwrap_or_else(|| panic!("no metric {id}"))
            .value
            .clone()
    }

    fn primary(value: HealthValue) -> HealthText {
        match value {
            HealthValue::Text { primary, .. } => primary,
            other => panic!("not a text value: {other:?}"),
        }
    }

    fn client() -> VTubeClient {
        VTubeClient::new_for_test("ws://127.0.0.1:8001/")
    }

    fn model_tile(health: (bool, &str), param_count: Option<u32>) -> HealthValue {
        let c = client();
        {
            let mut s = c.health.state.write_recover();
            s.model_loaded = health.0;
            s.model_name = health.1.to_owned();
        }
        c.content.state.write_recover().current_model_param_count = param_count;
        metric_value(&c.metrics(), &MODEL_METRIC)
    }

    mod update_from_event {
        use super::*;

        #[test]
        fn model_loaded_updates_model_metric() {
            let c = client();
            let mut rx = c.health.tx.subscribe();

            update_from_event(&model_loaded("MyAvatar"), &c.health.state, &c.health.tx);

            let delta = rx.try_recv().unwrap();
            assert_eq!(delta.metric, MODEL_METRIC);
            assert!(matches!(
                delta.new_value,
                HealthValue::Text { ref primary, .. } if *primary == model_name("MyAvatar")
            ));
        }

        #[test]
        fn tracking_change_updates_tracking_metric() {
            let c = client();
            let mut rx = c.health.tx.subscribe();

            update_from_event(&tracking(true), &c.health.state, &c.health.tx);

            let delta = rx.try_recv().unwrap();
            assert_eq!(delta.metric, TRACKING_METRIC);
            assert!(matches!(
                delta.new_value,
                HealthValue::Status { active: true, .. }
            ));
        }

        #[test]
        fn emits_nothing_when_model_state_repeats() {
            let (tx, snap) = make_health_channel();
            let event = model_loaded("SameAvatar");
            update_from_event(&event, &snap, &tx);
            let mut rx = tx.subscribe();

            update_from_event(&event, &snap, &tx);

            assert!(rx.try_recv().is_err());
        }

        #[test]
        fn emits_nothing_when_tracking_matches_initial_state() {
            let (tx, snap) = make_health_channel();
            let mut rx = tx.subscribe();

            update_from_event(&tracking(false), &snap, &tx);

            assert!(rx.try_recv().is_err());
        }
    }

    mod metrics {
        use super::*;

        #[test]
        fn declare_unique_ids() {
            let metrics = client().metrics();

            let ids: std::collections::HashSet<_> = metrics.iter().map(|m| &m.id).collect();

            assert_eq!(ids.len(), metrics.len());
        }

        #[test]
        fn declare_only_catalogued_labels() {
            let uncatalogued: Vec<String> = client()
                .metrics()
                .into_iter()
                .map(|metric| metric.id)
                .filter(|id| {
                    !crate::vocabulary::messages::VTUBE_MESSAGES
                        .codes
                        .contains(id.label().code())
                })
                .map(|id| id.to_string())
                .collect();

            assert_eq!(uncatalogued, Vec::<String>::new());
        }

        #[test]
        fn report_content_counts() {
            let c = client();
            {
                let mut s = c.content.state.write_recover();
                s.expressions = vec![expression_item(), expression_item(), expression_item()];
                s.item_count = Some(7);
            }

            let metrics = c.metrics();

            assert_eq!(
                (
                    primary(metric_value(&metrics, &EXPRESSIONS_METRIC)),
                    primary(metric_value(&metrics, &ITEMS_METRIC)),
                ),
                (HealthText::Count(3), HealthText::Count(7))
            );
        }

        #[test]
        fn report_zero_items_when_snapshot_empty() {
            let metrics = client().metrics();

            assert_eq!(
                primary(metric_value(&metrics, &ITEMS_METRIC)),
                HealthText::Count(0)
            );
        }
    }

    mod model_tile {
        use super::*;

        #[test]
        fn shows_name_with_parameter_count_when_loaded() {
            assert_eq!(
                model_tile((true, "MyAvatar"), Some(42)),
                HealthValue::Text {
                    primary: model_name("MyAvatar"),
                    secondary: Some(messages::health_model_parameters(42).into()),
                }
            );
        }

        #[test]
        fn shows_name_alone_when_parameter_count_unknown() {
            assert_eq!(
                model_value("MyAvatar", None),
                HealthValue::Text {
                    primary: model_name("MyAvatar"),
                    secondary: None,
                }
            );
        }

        #[rstest]
        #[case::empty_snapshot((false, ""))]
        #[case::unloaded_with_stale_name((false, "GoneAvatar"))]
        #[case::loaded_without_name((true, ""))]
        fn reads_not_loaded(#[case] health: (bool, &str)) {
            assert_eq!(model_tile(health, None), no_model());
        }
    }

    mod apply_model {
        use super::*;

        #[test]
        fn publishes_not_loaded_when_unloaded() {
            let (tx, snap) = make_health_channel();
            apply_model(true, "MyAvatar", Some(42), &snap, &tx);
            let mut rx = tx.subscribe();

            apply_model(false, "MyAvatar", Some(42), &snap, &tx);

            assert_eq!(rx.try_recv().unwrap().new_value, no_model());
        }
    }

    mod send_json_request {
        use super::*;
        use crate::error::VTubeError;

        #[tokio::test]
        async fn returns_not_connected_when_disconnected() {
            let result = client()
                .send_json_request("TestRequest", serde_json::json!({}))
                .await;

            assert!(
                matches!(result, Err(VTubeError::NotConnected)),
                "got {result:?}"
            );
        }
    }
}
