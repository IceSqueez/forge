use forge_platform_core::{HealthMetric, HealthMetricId, HealthText, HealthValue, poll_metrics};

use crate::messages;
use crate::status::{PollFailure, PollStatus};

const POLL_INTERVAL_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_POLL_INTERVAL);

pub(crate) fn metrics(status: &PollStatus) -> [HealthMetric; 4] {
    let [last_poll, last_error, last_donation] =
        poll_metrics(status, &messages::POLL_VOCABULARY, PollFailure::message);
    [
        last_poll,
        last_error,
        last_donation,
        HealthMetric {
            id: POLL_INTERVAL_METRIC,
            value: HealthValue::Text {
                primary: HealthText::Span(status.poll_interval),
                secondary: None,
            },
        },
    ]
}

#[cfg(test)]
mod tests {
    mod metrics {
        use std::collections::HashSet;
        use std::time::Duration;

        use crate::health::metrics;
        use crate::messages::DONATELLO_MESSAGES;
        use crate::status::PollStatus;

        fn metric_ids() -> Vec<forge_platform_core::HealthMetricId> {
            metrics(&PollStatus::initial(Duration::from_secs(30)))
                .into_iter()
                .map(|metric| metric.id)
                .collect()
        }

        #[test]
        fn ids_are_unique() {
            let ids = metric_ids();
            let unique: HashSet<_> = ids.iter().collect();

            assert_eq!(unique.len(), ids.len());
        }

        #[test]
        fn ids_are_catalogued() {
            let uncatalogued: Vec<_> = metric_ids()
                .into_iter()
                .filter(|id| !DONATELLO_MESSAGES.codes.contains(id.label().code()))
                .collect();

            assert!(uncatalogued.is_empty(), "{uncatalogued:?}");
        }
    }
}
