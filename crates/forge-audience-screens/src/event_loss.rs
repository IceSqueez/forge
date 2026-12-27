use forge_audience_state::{CHAT_HISTORY, CHAT_SEND_ROUTER, FOLLOW_KNOWLEDGE, VIEWER_TRACKER};
use forge_bus::{ConsumerLoss, DeliveryTier, EVENT_LOG, EVENT_TRAIL, LossCount, UNNAMED_OBSERVER};
use forge_components::tr;
use forge_engine::{RUN_HISTORY, TRIGGER_EVALUATOR};
use forge_host::event_relay_platform;
use forge_overlay_delivery::{LATEST_OVERLAYS, LATEST_VALUES};
use forge_ui_base::platform_display_name;

use crate::chat_feed_bridge::UI_CHAT_FEED;

pub const UI_EVENTS: &str = "ui_events";
const UI_CHAT_DISPLAY: &str = "ui_chat_display";

#[derive(Default)]
pub struct EventLoss {
    consumers: Vec<ConsumerLoss>,
    display_dropped: u64,
}

impl EventLoss {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply_report(&mut self, report: Vec<ConsumerLoss>) -> bool {
        if self.consumers == report {
            return false;
        }
        self.consumers = report;
        true
    }

    pub(crate) fn record_display_dropped(&mut self, messages: u64) -> bool {
        if messages == 0 {
            return false;
        }
        self.display_dropped = self.display_dropped.saturating_add(messages);
        true
    }

    pub fn rows(&self) -> Vec<ConsumerLoss> {
        let display = (self.display_dropped > 0).then(|| ConsumerLoss {
            consumer: UI_CHAT_DISPLAY,
            tier: DeliveryTier::Observer,
            loss: LossCount {
                skipped: self.display_dropped,
                ..LossCount::default()
            },
        });
        let mut rows: Vec<ConsumerLoss> = self
            .consumers
            .iter()
            .filter(|row| row.loss.total() > 0)
            .cloned()
            .chain(display)
            .collect();
        rows.sort_by(|a, b| {
            b.loss
                .priority_dropped
                .cmp(&a.loss.priority_dropped)
                .then(b.loss.total().cmp(&a.loss.total()))
                .then(a.consumer.cmp(b.consumer))
        });
        rows
    }

    pub fn total(&self) -> u64 {
        self.consumers
            .iter()
            .fold(self.display_dropped, |sum, row| {
                sum.saturating_add(row.loss.total())
            })
    }

    pub fn priority_dropped(&self) -> u64 {
        self.consumers.iter().fold(0, |sum: u64, row| {
            sum.saturating_add(row.loss.priority_dropped)
        })
    }
}

pub fn consumer_label(consumer: &str) -> String {
    if let Some(platform) = event_relay_platform(consumer) {
        return tr!(
            "event_loss_consumer_platform_event_relay",
            platform = platform_display_name(platform)
        );
    }
    match consumer {
        TRIGGER_EVALUATOR => tr!("event_loss_consumer_trigger_evaluator"),
        EVENT_LOG => tr!("event_loss_consumer_event_log"),
        CHAT_HISTORY => tr!("event_loss_consumer_chat_history"),
        CHAT_SEND_ROUTER => tr!("event_loss_consumer_chat_send_router"),
        FOLLOW_KNOWLEDGE => tr!("event_loss_consumer_follow_knowledge"),
        VIEWER_TRACKER => tr!("event_loss_consumer_viewer_tracker"),
        LATEST_VALUES => tr!("event_loss_consumer_latest_values"),
        LATEST_OVERLAYS => tr!("event_loss_consumer_latest_overlays"),
        RUN_HISTORY => tr!("event_loss_consumer_run_history"),
        EVENT_TRAIL => tr!("event_loss_consumer_event_trail"),
        UNNAMED_OBSERVER => tr!("event_loss_consumer_observer"),
        UI_EVENTS => tr!("event_loss_consumer_ui_events"),
        UI_CHAT_FEED => tr!("event_loss_consumer_ui_chat_feed"),
        UI_CHAT_DISPLAY => tr!("event_loss_consumer_ui_chat_display"),
        other => other.replace('_', " "),
    }
}

pub fn tier_label(tier: DeliveryTier) -> String {
    match tier {
        DeliveryTier::Critical => tr!("event_loss_tier_critical"),
        DeliveryTier::Observer => tr!("event_loss_tier_observer"),
    }
}

pub fn breakdown(loss: &LossCount) -> String {
    let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    let mut parts = Vec::new();
    if loss.priority_dropped > 0 {
        parts.push(tr!(
            "event_loss_part_priority",
            count = count(loss.priority_dropped)
        ));
    }
    if loss.bulk_dropped > 0 {
        parts.push(tr!(
            "event_loss_part_bulk",
            count = count(loss.bulk_dropped)
        ));
    }
    if loss.skipped > 0 {
        parts.push(tr!("event_loss_part_skipped", count = count(loss.skipped)));
    }
    if loss.unwritten > 0 {
        parts.push(tr!(
            "event_loss_part_unwritten",
            count = count(loss.unwritten)
        ));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use forge_audience_state::VIEWER_TRACKER;
    use forge_bus::EVENT_LOG;
    use forge_bus::{ConsumerLoss, DeliveryTier, LossCount};
    use forge_engine::{RUN_HISTORY, TRIGGER_EVALUATOR};

    use forge_audience_state::{CHAT_HISTORY, FOLLOW_KNOWLEDGE};
    use forge_bus::{EVENT_TRAIL, UNNAMED_OBSERVER};
    use forge_host::test_support::event_relay_consumer;
    use forge_overlay_delivery::{LATEST_OVERLAYS, LATEST_VALUES};
    use rstest::rstest;

    use super::{EventLoss, UI_CHAT_DISPLAY, UI_CHAT_FEED, UI_EVENTS, breakdown, consumer_label};

    fn lost(consumer: &'static str, tier: DeliveryTier, loss: LossCount) -> ConsumerLoss {
        ConsumerLoss {
            consumer,
            tier,
            loss,
        }
    }

    fn priority(n: u64) -> LossCount {
        LossCount {
            priority_dropped: n,
            ..LossCount::default()
        }
    }

    fn skipped(n: u64) -> LossCount {
        LossCount {
            skipped: n,
            ..LossCount::default()
        }
    }

    fn row_names(loss: &EventLoss) -> Vec<&'static str> {
        loss.rows().iter().map(|row| row.consumer).collect()
    }

    fn mixed_report() -> Vec<ConsumerLoss> {
        vec![
            lost(
                TRIGGER_EVALUATOR,
                DeliveryTier::Critical,
                LossCount {
                    priority_dropped: 2,
                    bulk_dropped: 3,
                    skipped: 0,
                    unwritten: 1,
                },
            ),
            lost(EVENT_LOG, DeliveryTier::Critical, priority(5)),
            lost(UI_EVENTS, DeliveryTier::Observer, skipped(7)),
        ]
    }

    mod report {
        use super::*;

        #[test]
        fn zero_losses_add_no_rows() {
            let mut loss = EventLoss::new();
            loss.apply_report(vec![
                lost(EVENT_LOG, DeliveryTier::Critical, LossCount::default()),
                lost(UI_EVENTS, DeliveryTier::Observer, LossCount::default()),
            ]);

            assert_eq!(
                (loss.rows().len(), loss.total(), loss.priority_dropped()),
                (0, 0, 0)
            );
        }

        #[test]
        fn total_sums_every_consumer_with_display_drops() {
            let mut loss = EventLoss::new();
            loss.apply_report(mixed_report());
            loss.record_display_dropped(4);

            assert_eq!(loss.total(), 22);
        }

        #[test]
        fn priority_dropped_counts_only_priority_lane() {
            let mut loss = EventLoss::new();
            loss.apply_report(mixed_report());
            loss.record_display_dropped(4);

            assert_eq!(loss.priority_dropped(), 7);
        }

        #[test]
        fn rows_order_priority_first_then_larger_total_then_name() {
            let mut loss = EventLoss::new();
            loss.apply_report(vec![
                lost(UI_EVENTS, DeliveryTier::Observer, skipped(50)),
                lost(VIEWER_TRACKER, DeliveryTier::Critical, skipped(3)),
                lost(EVENT_LOG, DeliveryTier::Critical, priority(1)),
                lost(TRIGGER_EVALUATOR, DeliveryTier::Critical, priority(4)),
                lost(RUN_HISTORY, DeliveryTier::Critical, skipped(3)),
            ]);

            assert_eq!(
                row_names(&loss),
                [
                    TRIGGER_EVALUATOR,
                    EVENT_LOG,
                    UI_EVENTS,
                    RUN_HISTORY,
                    VIEWER_TRACKER
                ]
            );
        }

        #[rstest]
        #[case::identical(priority(1), false)]
        #[case::grown(priority(2), true)]
        fn reports_change_only_when_losses_differ(#[case] next: LossCount, #[case] changed: bool) {
            let mut loss = EventLoss::new();
            loss.apply_report(vec![lost(EVENT_LOG, DeliveryTier::Critical, priority(1))]);

            assert_eq!(
                loss.apply_report(vec![lost(EVENT_LOG, DeliveryTier::Critical, next)]),
                changed
            );
        }

        #[test]
        fn new_report_keeps_display_drops() {
            let mut loss = EventLoss::new();
            loss.record_display_dropped(3);
            loss.apply_report(vec![lost(EVENT_LOG, DeliveryTier::Critical, priority(1))]);

            loss.apply_report(Vec::new());

            assert_eq!(loss.total(), 3);
        }
    }

    mod display_drops {
        use super::*;

        #[test]
        fn accumulate_into_own_row() {
            let mut loss = EventLoss::new();
            loss.record_display_dropped(2);
            loss.record_display_dropped(3);

            assert_eq!(
                loss.rows(),
                [lost(UI_CHAT_DISPLAY, DeliveryTier::Observer, skipped(5))]
            );
        }

        #[test]
        fn zero_is_no_change_without_row() {
            let mut loss = EventLoss::new();

            assert_eq!(
                (loss.record_display_dropped(0), loss.rows().len()),
                (false, 0)
            );
        }
    }

    #[rstest]
    #[case::mixed_kinds(
        LossCount {
            priority_dropped: 1,
            bulk_dropped: 0,
            skipped: 4,
            unwritten: 2,
        },
        "1 priority dropped · 4 skipped · 2 not saved"
    )]
    #[case::bulk_only(
        LossCount {
            priority_dropped: 0,
            bulk_dropped: 6,
            skipped: 0,
            unwritten: 0,
        },
        "6 bulk dropped"
    )]
    fn breakdown_lists_nonzero_kinds_in_lane_order(
        #[case] count: LossCount,
        #[case] expected: &str,
    ) {
        crate::test_support::install_language(forge_storage::Language::En);

        assert_eq!(
            breakdown(&count).replace(crate::test_support::FORMAT_ISOLATES, ""),
            expected
        );
    }

    mod consumer_label {
        use super::*;

        #[rstest]
        fn translates_known_consumer(
            #[values(forge_storage::Language::En, forge_storage::Language::Uk)]
            language: forge_storage::Language,
            #[values(
                TRIGGER_EVALUATOR,
                EVENT_LOG,
                CHAT_HISTORY,
                FOLLOW_KNOWLEDGE,
                VIEWER_TRACKER,
                LATEST_VALUES,
                LATEST_OVERLAYS,
                RUN_HISTORY,
                EVENT_TRAIL,
                UNNAMED_OBSERVER,
                UI_EVENTS,
                UI_CHAT_FEED,
                UI_CHAT_DISPLAY,
                event_relay_consumer(forge_types::PlatformId::Twitch),
                event_relay_consumer(forge_types::PlatformId::YouTube),
                event_relay_consumer(forge_types::PlatformId::Kick)
            )]
            consumer: &str,
        ) {
            crate::test_support::install_language(language);

            let label = consumer_label(consumer);

            assert!(
                label != consumer.replace('_', " ") && !label.starts_with("event_loss_"),
                "{label:?}"
            );
        }

        #[test]
        fn unknown_consumer_reads_as_spaced_name() {
            assert_eq!(consumer_label("custom_script_sink"), "custom script sink");
        }
    }
}
