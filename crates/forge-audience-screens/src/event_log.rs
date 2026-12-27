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
            Some(FeedKind::ChatSendFailed(failed)) => failed.error.clone(),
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

#[cfg(test)]
mod tests {
    use forge_events::{
        ActingSender, ActionDone, ActionStarted, ChatSendFailed, ChatSent, CommandMatched,
        QuickActionDone, RunOutcome, ScriptLogLevel, ScriptLogged, SenderRole, SubActionDone,
        SubActionRun, TimerTick, TypedEvent,
    };
    use forge_host::test_support::twitch_sender_fallback_warning;
    use forge_storage::Language;
    use forge_types::{ActionId, TriggerInstanceId};
    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::platform_event_catalog;

    const TWITCH_CHAT: &str =
        include_str!("../../forge-platform-twitch/tests/fixtures/published_chat_message.json");
    const YOUTUBE_CHAT: &str =
        include_str!("../../forge-platform-youtube/tests/fixtures/published_chat_message.json");
    const KICK_CHAT: &str =
        include_str!("../../forge-platform-kick/tests/fixtures/published_chat_message.json");

    fn published_event(fixture: &str) -> Event {
        let fixture: serde_json::Value = serde_json::from_str(fixture).unwrap();
        Event::new(
            serde_json::from_value(fixture["source"].clone()).unwrap(),
            fixture["kind"].as_str().unwrap(),
            fixture["payload"].clone(),
        )
    }

    fn item(event: &Event) -> EventItem {
        EventLog::item_from_event(event, platform_event_catalog().of(event))
    }

    fn summary(event: &Event) -> String {
        let role = platform_event_catalog().role_of(event);
        EventLog::summarize(event, FeedKind::of(event, role).as_ref())
    }

    fn action_done(outcome: RunOutcome) -> Event {
        ActionDone {
            action_id: ActionId::new(),
            action_name: "Shoutout".to_owned(),
            outcome,
            total_ms: 40,
            manual_test: false,
            reason: None,
            reason_text: None,
        }
        .into_event(EventSource::Core, None)
    }

    fn sub_action_done(outcome: RunOutcome) -> Event {
        SubActionDone {
            step_index: 0,
            kind: "chat.send".to_owned(),
            outcome,
            duration_ms: 2,
            message: None,
            message_text: None,
            integration: None,
        }
        .into_event(EventSource::Core, None)
    }

    fn quick_action_done(outcome: RunOutcome) -> Event {
        QuickActionDone {
            kind: "obs.scene".to_owned(),
            outcome,
            label: "Go live".to_owned(),
            builtin_id: "obs".to_owned(),
        }
        .into_event(EventSource::Obs, None)
    }

    fn script_log(level: ScriptLogLevel) -> Event {
        ScriptLogged {
            level,
            message: "tick".to_owned(),
            script_id: None,
        }
        .into_event(EventSource::Rhai, None)
    }

    fn twitch(kind: &str) -> Event {
        Event::new(EventSource::Twitch, kind, serde_json::json!({}))
    }

    fn mixed_feed() -> Vec<(&'static str, Event)> {
        vec![
            ("sub", twitch("twitch.channel.subscribe")),
            ("follow", twitch("twitch.channel.follow")),
            ("cheer", twitch("twitch.channel.cheer")),
            ("raid", twitch("twitch.channel.raid")),
            ("chat", published_event(KICK_CHAT)),
            (
                "sent",
                ChatSent {
                    channel: "twitch".to_owned(),
                    message: "hi".to_owned(),
                    reply_to_message_id: None,
                    sent_as: Some(ActingSender {
                        role: SenderRole::Bot,
                        login: "forgebot".to_owned(),
                    }),
                    message_id: None,
                }
                .into_event(EventSource::Twitch, None),
            ),
            (
                "send_failed",
                ChatSendFailed {
                    channel: "kick".to_owned(),
                    error: "rate limited".to_owned(),
                    delivery: forge_events::FailedDelivery::NotDelivered,
                }
                .into_event(EventSource::Kick, None),
            ),
            (
                "step",
                SubActionRun {
                    step_index: 0,
                    kind: "subscription.check".to_owned(),
                }
                .into_event(EventSource::Core, None),
            ),
            ("action_failed", action_done(RunOutcome::Failed)),
            ("script_error", script_log(ScriptLogLevel::Error)),
            ("action_ok", action_done(RunOutcome::Success)),
        ]
    }

    fn chat_message() -> Event {
        Event::new(EventSource::Twitch, "twitch.chat", serde_json::Value::Null)
    }

    fn noise() -> Event {
        Event::new(EventSource::Core, "core.noise", serde_json::Value::Null)
    }

    fn action_started_by(cause: &Event) -> Event {
        ActionStarted {
            action_id: ActionId::new(),
            action_name: "Shoutout".to_owned(),
            sub_action_count: 1,
        }
        .into_event(EventSource::Core, Some(cause.id))
    }

    fn command_matched_by(cause: &Event) -> Event {
        CommandMatched {
            command: "!so".to_owned(),
            kind_id: "twitch.chat".to_owned(),
        }
        .into_event(EventSource::Core, Some(cause.id))
    }

    fn logged(log: &mut EventLog, event: &Event) {
        log.record(event);
    }

    fn logged_noise(log: &mut EventLog, count: usize) {
        for _ in 0..count {
            logged(log, &noise());
        }
    }

    fn item_id(event: &Event) -> SharedString {
        item(event).id
    }

    fn cleared() -> (EventLog, SharedString, u64) {
        let mut log = EventLog::default();
        let cause = chat_message();
        let id = item_id(&cause);
        logged(&mut log, &cause);
        logged(&mut log, &action_started_by(&cause));
        logged(&mut log, &command_matched_by(&cause));
        let end_before_clear = log.end_seq();
        log.clear();
        (log, id, end_before_clear)
    }

    fn from(platform: PlatformId, mut event: Event) -> Event {
        event.data_origin = DataOrigin::Platform(platform);
        event
    }

    fn logged_kinds(log: &EventLog) -> Vec<String> {
        log.items()
            .iter()
            .map(|item| item.kind.to_string())
            .collect()
    }

    mod summary {
        use super::*;

        #[rstest]
        #[case::twitch(TWITCH_CHAT, "Viewer32: Hi chat @streamer Kappa")]
        #[case::youtube(YOUTUBE_CHAT, "Глядач Ютубу: привіт з ютубу")]
        #[case::kick(KICK_CHAT, "kick-viewer: gg kick chat")]
        fn chat_shows_author_with_text(#[case] fixture: &str, #[case] expected: &str) {
            assert_eq!(summary(&published_event(fixture)), expected);
        }

        #[rstest]
        #[case::missing(None)]
        #[case::unreadable(Some(serde_json::json!("not an envelope")))]
        fn chat_empty_without_readable_envelope(#[case] envelope: Option<serde_json::Value>) {
            let mut event = published_event(TWITCH_CHAT);
            let payload = event.payload.as_object_mut().unwrap();
            payload.remove(ChatPayload::KEY);
            if let Some(envelope) = envelope {
                payload.insert(ChatPayload::KEY.to_owned(), envelope);
            }

            assert_eq!(summary(&event), "");
        }

        #[test]
        fn timer_reads_interval_in_minutes() {
            install_language(Language::En);
            let tick = TimerTick {
                instance_id: TriggerInstanceId::new(),
                interval_minutes: 15,
                message_count: 3,
            }
            .into_event(EventSource::Timer, None);

            let text = summary(&tick).replace(crate::test_support::FORMAT_ISOLATES, "");

            assert_eq!(text, "every 15 min");
        }

        #[test]
        fn failed_send_is_platform_reason() {
            let failed = ChatSendFailed {
                channel: "kick".to_owned(),
                error: "slow mode".to_owned(),
                delivery: forge_events::FailedDelivery::Unconfirmed,
            }
            .into_event(EventSource::Kick, None);

            assert_eq!(summary(&failed), "slow mode");
        }

        #[rstest]
        #[case::success(RunOutcome::Success, "success")]
        #[case::failed(RunOutcome::Failed, "failed")]
        #[case::skipped(RunOutcome::Skipped, "skipped")]
        fn action_done_is_wire_outcome_word(#[case] outcome: RunOutcome, #[case] expected: &str) {
            assert_eq!(summary(&action_done(outcome)), expected);
        }
    }

    mod item {
        use super::*;

        #[rstest]
        #[case::twitch(TWITCH_CHAT, "Viewer32", "twitch")]
        #[case::youtube(YOUTUBE_CHAT, "Глядач Ютубу", "youtube")]
        #[case::kick(KICK_CHAT, "kick-viewer", "kick")]
        fn acting_user_is_chat_author_on_publishing_platform(
            #[case] fixture: &str,
            #[case] author: &str,
            #[case] platform: &str,
        ) {
            let item = item(&published_event(fixture));

            assert_eq!(
                (item.user_login.as_ref(), item.user_platform.as_ref()),
                (author, platform)
            );
        }

        #[test]
        fn export_keeps_event_instant_as_iso_utc() {
            let mut event = published_event(TWITCH_CHAT);
            event.timestamp = time::OffsetDateTime::from_unix_timestamp(1_773_617_400).unwrap()
                + time::Duration::milliseconds(90);

            let exported = serde_json::to_value(item(&event)).unwrap();

            assert_eq!(exported["timestamp"], "2026-03-15T23:30:00.09Z");
        }

        #[rstest]
        #[case::action_failed(action_done(RunOutcome::Failed), true)]
        #[case::action_success(action_done(RunOutcome::Success), false)]
        #[case::step_failed(sub_action_done(RunOutcome::Failed), true)]
        #[case::step_skipped(sub_action_done(RunOutcome::Skipped), false)]
        #[case::quick_failed(quick_action_done(RunOutcome::Failed), true)]
        #[case::quick_success(quick_action_done(RunOutcome::Success), false)]
        #[case::script_error(script_log(ScriptLogLevel::Error), true)]
        #[case::script_warn(script_log(ScriptLogLevel::Warn), false)]
        fn failures_render_as_errors(#[case] event: Event, #[case] failure: bool) {
            assert_eq!(item(&event).is_error, failure);
        }

        #[rstest]
        #[case::failure(EventSeverity::Failure, true, false)]
        #[case::warning(EventSeverity::Warning, false, true)]
        #[case::positive(EventSeverity::Positive, false, false)]
        #[case::neutral(EventSeverity::Neutral, false, false)]
        fn severity_decides_error_or_warning(
            #[case] severity: EventSeverity,
            #[case] error: bool,
            #[case] warning: bool,
        ) {
            let mut event = Event::new(EventSource::Core, "core.anything", serde_json::json!({}));
            event.severity = severity;
            let row = item(&event);

            assert_eq!((row.is_error, row.is_warning()), (error, warning));
        }

        #[test]
        fn failure_kind_name_alone_is_not_error() {
            let event = Event::new(
                EventSource::Kick,
                "kick.subscription.renewal_failed",
                serde_json::json!({}),
            );

            assert!(!item(&event).is_error);
        }

        #[rstest]
        #[case::warning(false, true)]
        #[case::error_wins(true, false)]
        fn sender_fallback_warns_unless_also_error(#[case] error: bool, #[case] warning: bool) {
            let fallback = twitch_sender_fallback_warning("chat.send", "bot is not connected");
            let mut row = item(&fallback);
            row.is_error = error;

            assert_eq!(row.is_warning(), warning);
        }
    }

    mod filter {
        use super::*;

        #[rstest]
        #[case::subs(EventFilter::Subs, vec!["sub", "follow"])]
        #[case::bits(EventFilter::Bits, vec!["cheer", "raid"])]
        #[case::chat(EventFilter::Chat, vec!["chat", "sent", "send_failed"])]
        #[case::errors(EventFilter::Errors, vec!["send_failed", "action_failed", "script_error"])]
        #[case::all(
            EventFilter::All,
            vec![
                "sub", "follow", "cheer", "raid", "chat", "sent", "send_failed", "step",
                "action_failed", "script_error", "action_ok",
            ]
        )]
        fn keeps_only_its_items(#[case] filter: EventFilter, #[case] expected: Vec<&str>) {
            let mut log = EventLog::default();
            log.set_categories(platform_event_catalog());
            let feed = mixed_feed();
            for (_, event) in &feed {
                log.record(event);
            }

            let matching: Vec<&str> = log
                .items()
                .iter()
                .zip(&feed)
                .filter(|(item, _)| item.matches(filter))
                .map(|(_, (name, _))| *name)
                .collect();

            assert_eq!(matching, expected);
        }

        #[test]
        fn twitch_chat_without_cheer_not_under_bits() {
            let mut log = EventLog::default();
            log.set_categories(platform_event_catalog());
            log.record(&published_event(TWITCH_CHAT));

            assert!(!log.items()[0].matches(EventFilter::Bits));
        }
    }

    mod ring {
        use super::*;

        #[rstest]
        #[case::full(RING_CAP, (0, RING_CAP as u64, RING_CAP))]
        #[case::one_over(RING_CAP + 1, (1, RING_CAP as u64 + 1, RING_CAP))]
        fn keeps_capacity_evicting_only_past_it(
            #[case] logged: usize,
            #[case] expected: (u64, u64, usize),
        ) {
            let mut log = EventLog::default();

            logged_noise(&mut log, logged);

            assert_eq!(
                (log.first_seq(), log.end_seq(), log.items().len()),
                expected
            );
        }

        #[test]
        fn evicted_action_stops_counting_toward_cause_one_at_time() {
            let mut log = EventLog::default();
            let cause = chat_message();
            let id = item_id(&cause);
            logged(&mut log, &cause);
            logged(&mut log, &action_started_by(&cause));
            logged(&mut log, &action_started_by(&cause));
            let live = log.causation().downstream_of(&id);

            logged_noise(&mut log, RING_CAP - 1);
            let first_evicted = log.causation().downstream_of(&id);
            logged_noise(&mut log, 1);
            let second_evicted = log.causation().downstream_of(&id);

            assert_eq!((live, first_evicted, second_evicted), (2, 1, 0));
        }

        #[test]
        fn cause_stays_matched_until_last_command_match_evicted() {
            let mut log = EventLog::default();
            let cause = chat_message();
            let id = item_id(&cause);
            logged(&mut log, &cause);
            logged(&mut log, &command_matched_by(&cause));
            logged(&mut log, &command_matched_by(&cause));

            logged_noise(&mut log, RING_CAP - 1);
            let one_left = log.causation().is_matched(&id);
            logged_noise(&mut log, 1);
            let none_left = log.causation().is_matched(&id);

            assert_eq!((one_left, none_left), (true, false));
        }

        #[test]
        fn clear_forgets_causation() {
            let (log, id, _) = cleared();

            assert_eq!(
                (
                    log.causation().downstream_of(&id),
                    log.causation().is_matched(&id)
                ),
                (0, false)
            );
        }

        #[test]
        fn clear_never_reuses_sequence_number() {
            let (log, _, end_before_clear) = cleared();

            assert_eq!(
                (log.first_seq(), log.end_seq()),
                (end_before_clear, end_before_clear)
            );
        }

        #[test]
        fn paused_action_is_not_listed_or_counted() {
            let mut log = EventLog::default();
            let cause = chat_message();
            let id = item_id(&cause);
            logged(&mut log, &cause);

            log.toggle_paused();
            logged(&mut log, &action_started_by(&cause));

            assert_eq!(
                (log.causation().downstream_of(&id), log.items().len()),
                (0, 1)
            );
        }
    }

    mod forget_platform {
        use super::*;

        #[test]
        fn drops_its_erased_items() {
            let mut log = EventLog::default();
            logged(
                &mut log,
                &Event::new(EventSource::Twitch, "twitch.chat", serde_json::Value::Null),
            );
            logged(
                &mut log,
                &Event::new(EventSource::Core, "core.local", serde_json::Value::Null),
            );

            let changed = log.forget_platform(PlatformId::Twitch);

            assert_eq!(
                (changed, logged_kinds(&log)),
                (true, vec!["core.local".to_owned()])
            );
        }

        #[test]
        fn renumbers_survivors_after_old_end() {
            let mut log = EventLog::default();
            logged(&mut log, &chat_message());
            logged(&mut log, &noise());
            logged(&mut log, &noise());
            let end_before = log.end_seq();

            log.forget_platform(PlatformId::Twitch);

            assert_eq!(
                (log.first_seq(), log.end_seq()),
                (end_before, end_before + 2)
            );
        }

        #[test]
        fn recounts_causation_of_survivors() {
            let mut log = EventLog::default();
            let erased_cause = chat_message();
            let kept_cause = Event::new(EventSource::Kick, "kick.chat", serde_json::Value::Null);
            logged(&mut log, &erased_cause);
            logged(
                &mut log,
                &from(PlatformId::Twitch, action_started_by(&erased_cause)),
            );
            logged(&mut log, &kept_cause);
            logged(
                &mut log,
                &from(PlatformId::Kick, action_started_by(&kept_cause)),
            );
            logged(
                &mut log,
                &from(PlatformId::Kick, command_matched_by(&kept_cause)),
            );

            log.forget_platform(PlatformId::Twitch);

            let causation = log.causation();
            assert_eq!(
                (
                    causation.downstream_of(&item_id(&erased_cause)),
                    causation.downstream_of(&item_id(&kept_cause)),
                    causation.is_matched(&item_id(&kept_cause)),
                ),
                (0, 1, true)
            );
        }

        #[test]
        fn changes_nothing_without_matching_item() {
            let mut log = EventLog::default();
            logged(
                &mut log,
                &Event::new(EventSource::Kick, "kick.chat", serde_json::Value::Null),
            );
            logged(&mut log, &noise());

            let changed = log.forget_platform(PlatformId::Twitch);

            assert_eq!(
                (changed, log.first_seq(), log.end_seq(), log.items().len()),
                (false, 0, 2, 2)
            );
        }
    }
}
