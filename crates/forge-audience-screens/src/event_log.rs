use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use forge_engine::timer_every_message;
use forge_events::{Event, EventSeverity, EventSource};
use forge_registry::TriggerCategory;
use forge_types::{ChatPayload, ChatSegment, DataOrigin, PlatformId};
use gpui::SharedString;
use serde::Serialize;
use time::OffsetDateTime;

use crate::event_categories::{EventCategories, EventClasses};
use crate::feed_kind::FeedKind;
use forge_ui_base::resolve_message;

const RING_CAP: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum EventFilter {
    #[default]
    All,
    Chat,
    Subs,
    Bits,
    Timers,
    Obs,
    Errors,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct EventItem {
    pub(crate) id: SharedString,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) timestamp: OffsetDateTime,
    pub(crate) source: EventSource,
    pub(crate) kind: SharedString,
    pub(crate) summary: SharedString,
    pub(crate) caused_by: Option<SharedString>,
    pub(crate) sub_action_count: Option<u32>,
    pub(crate) total_ms: Option<f64>,
    pub(crate) is_error: bool,
    #[serde(skip)]
    pub(crate) severity: EventSeverity,
    pub(crate) replay: bool,
    pub(crate) user_login: SharedString,
    pub(crate) user_platform: SharedString,
    pub(crate) payload: serde_json::Value,
    #[serde(skip)]
    pub(crate) feed_kind: Option<FeedKind>,
    #[serde(skip)]
    pub(crate) categories: Vec<TriggerCategory>,
    #[serde(skip)]
    pub(crate) obs_owned: bool,
    #[serde(skip)]
    pub(crate) data_origin: DataOrigin,
}

impl EventItem {
    pub(crate) fn matches(&self, filter: EventFilter) -> bool {
        match filter {
            EventFilter::All => true,
            EventFilter::Chat => self.is_chat_activity(),
            EventFilter::Subs => self.has_category(TriggerCategory::Subscriptions),
            EventFilter::Bits => {
                self.has_category(TriggerCategory::Bits)
                    || self.has_category(TriggerCategory::Raids)
            }
            EventFilter::Timers => {
                self.source == EventSource::Timer
                    || matches!(self.feed_kind, Some(FeedKind::TimerTick(_)))
            }
            EventFilter::Obs => self.source == EventSource::Obs || self.obs_owned,
            EventFilter::Errors => self.is_error,
        }
    }

    pub(crate) fn has_category(&self, category: TriggerCategory) -> bool {
        self.categories.contains(&category)
    }

    pub(crate) fn is_warning(&self) -> bool {
        !self.is_error && self.severity == EventSeverity::Warning
    }

    fn is_chat_activity(&self) -> bool {
        self.has_category(TriggerCategory::Chat)
            || self
                .feed_kind
                .as_ref()
                .is_some_and(FeedKind::is_chat_activity)
    }
}

#[derive(Default)]
pub(crate) struct EventCausation {
    downstream: HashMap<SharedString, u32>,
    matched: HashMap<SharedString, u32>,
}

impl EventCausation {
    pub(crate) fn downstream_of(&self, id: &SharedString) -> u32 {
        self.downstream.get(id).copied().unwrap_or(0)
    }

    pub(crate) fn is_matched(&self, id: &SharedString) -> bool {
        self.matched.contains_key(id)
    }

    fn tally_of<'a>(
        &'a mut self,
        item: &EventItem,
    ) -> Option<(&'a mut HashMap<SharedString, u32>, SharedString)> {
        let cause = item.caused_by.clone()?;
        match item.feed_kind {
            Some(FeedKind::ActionStarted(_)) => Some((&mut self.downstream, cause)),
            Some(FeedKind::CommandMatched) => Some((&mut self.matched, cause)),
            _ => None,
        }
    }

    fn count(&mut self, item: &EventItem) {
        if let Some((tally, cause)) = self.tally_of(item) {
            *tally.entry(cause).or_default() += 1;
        }
    }

    fn forget(&mut self, item: &EventItem) {
        if let Some((tally, cause)) = self.tally_of(item)
            && let Some(left) = tally.get_mut(&cause)
        {
            *left = left.saturating_sub(1);
            if *left == 0 {
                tally.remove(&cause);
            }
        }
    }
}

#[derive(Default)]
pub struct EventLog {
    items: VecDeque<Arc<EventItem>>,
    first_seq: u64,
    causation: EventCausation,
    paused: bool,
    categories: EventCategories,
}

impl EventLog {
    pub fn set_categories(&mut self, categories: EventCategories) {
        self.categories = categories;
    }

    pub fn record(&mut self, event: &Event) {
        if self.paused {
            return;
        }
        let classes = self.categories.of(event);
        self.push(Self::item_from_event(event, classes));
    }

    pub(crate) fn items(&self) -> &VecDeque<Arc<EventItem>> {
        &self.items
    }

    pub(crate) fn first_seq(&self) -> u64 {
        self.first_seq
    }

    pub(crate) fn end_seq(&self) -> u64 {
        self.first_seq + self.items.len() as u64
    }

    pub(crate) fn causation(&self) -> &EventCausation {
        &self.causation
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.paused
    }

    pub(crate) fn toggle_paused(&mut self) -> bool {
        self.paused = !self.paused;
        self.paused
    }

    pub(crate) fn clear(&mut self) {
        self.first_seq = self.end_seq();
        self.items.clear();
        self.causation = EventCausation::default();
    }

    pub fn forget_platform(&mut self, platform: PlatformId) -> bool {
        let erased = |item: &Arc<EventItem>| item.data_origin.is_erased_with(platform);
        if !self.items.iter().any(erased) {
            return false;
        }
        let kept: Vec<Arc<EventItem>> = self
            .items
            .iter()
            .filter(|item| !erased(item))
            .cloned()
            .collect();
        self.clear();
        for item in kept {
            self.causation.count(&item);
            self.items.push_back(item);
        }
        true
    }

    pub(crate) fn push(&mut self, item: EventItem) {
        if self.paused {
            return;
        }
        if self.items.len() >= RING_CAP
            && let Some(evicted) = self.items.pop_front()
        {
            self.first_seq += 1;
            self.causation.forget(&evicted);
        }
        self.causation.count(&item);
        self.items.push_back(Arc::new(item));
    }

    pub(crate) fn item_from_event(event: &Event, classes: EventClasses) -> EventItem {
        let EventClasses {
            categories,
            role,
            obs_owned,
            ..
        } = classes;
        let feed_kind = FeedKind::of(event, role);
        let summary = Self::summarize(event, feed_kind.as_ref());
        let (user_login, user_platform) = Self::acting_user(event, feed_kind.as_ref());
        let (sub_action_count, total_ms) = match &feed_kind {
            Some(FeedKind::ActionStarted(started)) => {
                (u32::try_from(started.sub_action_count).ok(), None)
            }
            Some(FeedKind::ActionDone(done)) => (None, Some(done.total_ms as f64)),
            _ => (None, None),
        };
        EventItem {
            id: event.id.to_string().into(),
            timestamp: event.timestamp,
            source: event.source,
            kind: event.kind.clone().into(),
            summary: summary.into(),
            caused_by: event.caused_by.map(|id| SharedString::from(id.to_string())),
            sub_action_count,
            total_ms,
            is_error: event.severity == EventSeverity::Failure,
            severity: event.severity,
            replay: event.replay,
            user_login: user_login.into(),
            user_platform: user_platform.into(),
            payload: event.payload.clone(),
            feed_kind,
            categories,
            obs_owned,
            data_origin: event.data_origin,
        }
    }

    pub(crate) fn summarize(event: &Event, feed_kind: Option<&FeedKind>) -> String {
        match feed_kind {
            Some(FeedKind::ChatMessage) => match Self::chat_envelope(event) {
                Some(chat) => format!("{}: {}", chat.author, Self::chat_text(&chat.segments)),
                None => String::new(),
            },
            Some(FeedKind::TimerTick(tick)) => {
                resolve_message(&timer_every_message(tick.interval_minutes)).primary
            }
            Some(FeedKind::ActionStarted(started)) => started.action_name.clone(),
            Some(FeedKind::ActionDone(done)) => serde_json::to_value(done.outcome)
                .ok()
                .and_then(|outcome| outcome.as_str().map(str::to_owned))
                .unwrap_or_default(),
            _ => Self::first_text_field(&event.payload),
        }
    }

    fn first_text_field(payload: &serde_json::Value) -> String {
        for key in [
            "message", "name", "detail", "reason", "status", "state", "scene", "value",
        ] {
            if let Some(s) = payload.get(key).and_then(|v| v.as_str())
                && !s.is_empty()
            {
                return s.to_owned();
            }
        }
        String::new()
    }

    fn acting_user(event: &Event, feed_kind: Option<&FeedKind>) -> (String, String) {
        if !matches!(feed_kind, Some(FeedKind::ChatMessage)) {
            return (String::new(), String::new());
        }
        let login = Self::chat_envelope(event)
            .map(|chat| chat.author)
            .unwrap_or_default();
        let platform = event
            .source
            .to_platform_id()
            .map(|id| id.as_str().to_owned())
            .unwrap_or_default();
        (login, platform)
    }

    fn chat_envelope(event: &Event) -> Option<ChatPayload> {
        let value = event.payload.get(ChatPayload::KEY)?;
        serde_json::from_value(value.clone()).ok()
    }

    fn chat_text(segments: &[ChatSegment]) -> String {
        let mut out = String::new();
        for segment in segments {
            match segment {
                ChatSegment::Text { text } => out.push_str(text),
                ChatSegment::Mention { username } => {
                    out.push('@');
                    out.push_str(username);
                }
                ChatSegment::Emote { name, .. } => out.push_str(name),
            }
        }
        out
    }
}
