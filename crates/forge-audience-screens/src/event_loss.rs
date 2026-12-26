use forge_audience_state::{CHAT_HISTORY, FOLLOW_KNOWLEDGE, VIEWER_TRACKER};
use forge_bus::{ConsumerLoss, DeliveryTier, EVENT_LOG, EVENT_TRAIL, LossCount, UNNAMED_OBSERVER};
use forge_components::tr;
use forge_engine::{RUN_HISTORY, TRIGGER_EVALUATOR};
use forge_host::integration_factories::{
    KICK_EVENT_RELAY, TWITCH_EVENT_RELAY, YOUTUBE_EVENT_RELAY,
};
use forge_overlay_delivery::{LATEST_OVERLAYS, LATEST_VALUES};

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
    match consumer {
        TRIGGER_EVALUATOR => tr!("event_loss_consumer_trigger_evaluator"),
        EVENT_LOG => tr!("event_loss_consumer_event_log"),
        CHAT_HISTORY => tr!("event_loss_consumer_chat_history"),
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
        TWITCH_EVENT_RELAY => tr!("event_loss_consumer_twitch_event_relay"),
        YOUTUBE_EVENT_RELAY => tr!("event_loss_consumer_youtube_event_relay"),
        KICK_EVENT_RELAY => tr!("event_loss_consumer_kick_event_relay"),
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
