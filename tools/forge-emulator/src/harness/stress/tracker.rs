use std::collections::{BTreeMap, HashMap};

use forge_events::{ActionDone, ActionSkipped, ActionStarted, Event, EventSource, TypedEvent};
use forge_types::EventId;
use serde_json::Value;
use tokio::time::Instant;

use super::marker::find_marker;

const ACTION_START: &str = ActionStarted::KIND;
const ACTION_DONE: &str = ActionDone::KIND;
const ACTION_SKIPPED: &str = ActionSkipped::KIND;
const ACTION_NAME_POINTER: &str = "/action_name";
const OUTCOME_POINTER: &str = "/outcome";
const REASON_POINTER: &str = "/reason";
const ACTION_ID_POINTER: &str = "/action_id";
const DROPPED_KEY: &str = "dropped";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Leg {
    Ingest,
    Start,
    Done,
    Frame(usize),
    Reply,
}

#[derive(Debug, Clone, Copy)]
struct Injected {
    at: Instant,
    phase: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActionCounts {
    pub started: u64,
    pub done: u64,
    pub failed: u64,
    pub skipped: BTreeMap<String, u64>,
}

impl ActionCounts {
    pub fn skipped_total(&self) -> u64 {
        self.skipped.values().sum()
    }
}

#[derive(Debug)]
pub struct Tracker {
    actions: Vec<String>,
    runs: Vec<Vec<usize>>,
    injected: Vec<Injected>,
    injected_per_stimulus: Vec<u64>,
    cause: HashMap<EventId, u64>,
    started: HashMap<EventId, (u64, usize)>,
    action_ids: HashMap<String, usize>,
    counts: Vec<ActionCounts>,
    latencies: HashMap<(usize, Option<usize>, Leg), Vec<u32>>,
    pub twitch_events: u64,
    pub uncorrelated: u64,
    pub observer_dropped: u64,
    pub frames: Vec<u64>,
    pub page_dropped: Vec<u64>,
    pub replies: u64,
    pub other_kinds: BTreeMap<String, u64>,
}

impl Tracker {
    pub fn new(actions: Vec<String>, runs: Vec<Vec<usize>>, pages: usize) -> Self {
        let count = actions.len();
        let stimuli = runs.len();
        Self {
            actions,
            runs,
            injected: Vec::new(),
            injected_per_stimulus: vec![0; stimuli],
            cause: HashMap::new(),
            started: HashMap::new(),
            action_ids: HashMap::new(),
            counts: vec![ActionCounts::default(); count],
            latencies: HashMap::new(),
            twitch_events: 0,
            uncorrelated: 0,
            observer_dropped: 0,
            frames: vec![0; pages],
            page_dropped: vec![0; pages],
            replies: 0,
            other_kinds: BTreeMap::new(),
        }
    }

    pub fn injected(&mut self, seq: u64, stimulus: usize, phase: usize, at: Instant) {
        debug_assert_eq!(seq, self.injected.len() as u64);
        self.injected.push(Injected { at, phase });
        if let Some(count) = self.injected_per_stimulus.get_mut(stimulus) {
            *count += 1;
        }
    }

    pub fn injected_total(&self) -> u64 {
        self.injected.len() as u64
    }

    pub fn on_event(&mut self, event: &Event, arrived: Instant) {
        if event.source == EventSource::Twitch {
            self.twitch_events += 1;
            if let Some(seq) = marker_in(&event.payload) {
                self.cause.insert(event.id, seq);
                self.record(seq, Leg::Ingest, arrived);
            }
            return;
        }
        match event.kind.as_str() {
            ACTION_START => self.on_start(event, arrived),
            ACTION_DONE => self.on_done(event, arrived),
            ACTION_SKIPPED => self.on_skipped(event),
            kind => {
                *self.other_kinds.entry(kind.to_owned()).or_default() += 1;
                if let Some(seq) = event
                    .caused_by
                    .and_then(|cause| self.cause.get(&cause).copied())
                {
                    self.cause.insert(event.id, seq);
                }
            }
        }
    }

    fn on_start(&mut self, event: &Event, arrived: Instant) {
        let Some(action) = event
            .payload
            .pointer(ACTION_NAME_POINTER)
            .and_then(Value::as_str)
            .and_then(|name| self.action_index(name))
        else {
            return;
        };
        if let Some(id) = event
            .payload
            .pointer(ACTION_ID_POINTER)
            .and_then(Value::as_str)
        {
            self.action_ids.insert(id.to_owned(), action);
        }
        self.counts[action].started += 1;
        let Some(seq) = event
            .caused_by
            .and_then(|cause| self.cause.get(&cause).copied())
        else {
            self.uncorrelated += 1;
            return;
        };
        self.started.insert(event.id, (seq, action));
        self.record_for(seq, Some(action), Leg::Start, arrived);
    }

    fn on_done(&mut self, event: &Event, arrived: Instant) {
        let Some((seq, action)) = event
            .caused_by
            .and_then(|start| self.started.remove(&start))
        else {
            self.uncorrelated += 1;
            return;
        };
        let counts = &mut self.counts[action];
        counts.done += 1;
        if event
            .payload
            .pointer(OUTCOME_POINTER)
            .and_then(Value::as_str)
            != Some("success")
        {
            counts.failed += 1;
        }
        self.record_for(seq, Some(action), Leg::Done, arrived);
    }

    fn on_skipped(&mut self, event: &Event) {
        let Some(action) = event
            .payload
            .pointer(ACTION_ID_POINTER)
            .and_then(Value::as_str)
            .and_then(|id| self.action_ids.get(id).copied())
        else {
            self.uncorrelated += 1;
            return;
        };
        let reason = event
            .payload
            .pointer(REASON_POINTER)
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        *self.counts[action].skipped.entry(reason).or_default() += 1;
    }

    pub fn on_frame(&mut self, page: usize, frame: &Value, arrived: Instant) {
        if let Some(dropped) = frame.get(DROPPED_KEY).and_then(Value::as_u64) {
            if let Some(count) = self.page_dropped.get_mut(page) {
                *count += dropped;
            }
            return;
        }
        let Some(seq) = marker_in(frame) else {
            return;
        };
        if let Some(count) = self.frames.get_mut(page) {
            *count += 1;
        }
        self.record(seq, Leg::Frame(page), arrived);
    }

    pub fn on_reply(&mut self, body: Option<&Value>, arrived: Instant) {
        let Some(seq) = body.and_then(marker_in) else {
            return;
        };
        self.replies += 1;
        self.record(seq, Leg::Reply, arrived);
    }

    pub fn learn_action_id(&mut self, id: String, name: &str) {
        if let Some(action) = self.action_index(name) {
            self.action_ids.insert(id, action);
        }
    }

    pub fn action_index(&self, name: &str) -> Option<usize> {
        self.actions.iter().position(|action| action == name)
    }

    fn record(&mut self, seq: u64, leg: Leg, arrived: Instant) {
        self.record_for(seq, None, leg, arrived);
    }

    fn record_for(&mut self, seq: u64, action: Option<usize>, leg: Leg, arrived: Instant) {
        let Some(injected) = usize::try_from(seq).ok().and_then(|i| self.injected.get(i)) else {
            self.uncorrelated += 1;
            return;
        };
        let millis = arrived.saturating_duration_since(injected.at).as_millis();
        self.latencies
            .entry((injected.phase, action, leg))
            .or_default()
            .push(u32::try_from(millis).unwrap_or(u32::MAX));
    }

    pub fn latencies(&self, phase: usize, action: Option<usize>, leg: Leg) -> Option<&[u32]> {
        self.latencies.get(&(phase, action, leg)).map(Vec::as_slice)
    }

    pub fn counts(&self, action: usize) -> &ActionCounts {
        &self.counts[action]
    }

    pub fn unstarted(&self, action: usize) -> u64 {
        let expected = self.expected(action);
        let counts = &self.counts[action];
        expected.saturating_sub(counts.started + counts.skipped_total())
    }

    pub fn in_flight(&self, action: usize) -> u64 {
        let counts = &self.counts[action];
        counts.started.saturating_sub(counts.done)
    }

    pub fn expected(&self, action: usize) -> u64 {
        self.runs
            .iter()
            .zip(&self.injected_per_stimulus)
            .filter(|(runs, _)| runs.contains(&action))
            .map(|(_, injected)| *injected)
            .sum()
    }
}

fn marker_in(value: &Value) -> Option<u64> {
    match value {
        Value::String(text) => find_marker(text),
        Value::Array(items) => items.iter().find_map(marker_in),
        Value::Object(fields) => fields.values().find_map(marker_in),
        _ => None,
    }
}

pub fn percentile(samples: &[u32], pct: f64) -> Option<u32> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let rank = ((pct / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted.get(rank.clamp(1, sorted.len()) - 1).copied()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use forge_events::{CommandMatched, TimerTick, TypedEvent};
    use forge_platform_twitch::vocabulary::event_kinds::CHANNEL_CHAT_MESSAGE;
    use rstest::rstest;

    const CHAT_ACTION: usize = 0;
    const COMMAND_ACTION: usize = 1;

    fn tracker() -> Tracker {
        Tracker::new(
            vec!["Chat Message".to_owned(), "Hype Command".to_owned()],
            vec![vec![CHAT_ACTION], vec![CHAT_ACTION, COMMAND_ACTION]],
            1,
        )
    }

    fn twitch_event(text: &str) -> Event {
        Event::new(
            EventSource::Twitch,
            CHANNEL_CHAT_MESSAGE,
            json!({ "message": { "text": text } }),
        )
    }

    fn core(kind: &str, payload: Value, cause: EventId) -> Event {
        Event::child_of(EventSource::Core, kind, payload, cause)
    }

    fn start(name: &str, cause: EventId) -> Event {
        core(
            ACTION_START,
            json!({ "action_name": name, "action_id": format!("id-{name}") }),
            cause,
        )
    }

    fn done(cause: EventId, outcome: &str) -> Event {
        core(ACTION_DONE, json!({ "outcome": outcome }), cause)
    }

    mod latency {
        use super::*;

        fn full_chain() -> Tracker {
            let mut tracker = tracker();
            let t0 = Instant::now();
            tracker.injected(0, 0, 3, t0);
            let chat = twitch_event("hi ~q0~");
            tracker.on_event(&chat, t0 + Duration::from_millis(5));
            let started = start("Chat Message", chat.id);
            tracker.on_event(&started, t0 + Duration::from_millis(20));
            tracker.on_event(&done(started.id, "success"), t0 + Duration::from_millis(70));
            tracker.on_frame(
                0,
                &json!({ "content": { "message": "hi ~q0~" } }),
                t0 + Duration::from_millis(90),
            );
            tracker
        }

        #[rstest]
        #[case::ingest(None, Leg::Ingest, 5)]
        #[case::start(Some(CHAT_ACTION), Leg::Start, 20)]
        #[case::done(Some(CHAT_ACTION), Leg::Done, 70)]
        #[case::frame(None, Leg::Frame(0), 90)]
        fn times_leg_from_injection(
            #[case] action: Option<usize>,
            #[case] leg: Leg,
            #[case] expected_ms: u32,
        ) {
            assert_eq!(
                full_chain().latencies(3, action, leg).map(<[u32]>::to_vec),
                Some(vec![expected_ms])
            );
        }

        #[test]
        fn correlates_every_effect_of_full_chain() {
            assert_eq!(full_chain().uncorrelated, 0);
        }
    }

    mod trace {
        use super::*;

        #[test]
        fn follows_intermediate_event_to_injection() {
            let mut tracker = tracker();
            let t0 = Instant::now();
            tracker.injected(0, 1, 0, t0);
            let chat = twitch_event("!hype ~q0~");
            tracker.on_event(&chat, t0);
            let matched = core(CommandMatched::KIND, json!({}), chat.id);
            tracker.on_event(&matched, t0);
            tracker.on_event(
                &start("Hype Command", matched.id),
                t0 + Duration::from_millis(3),
            );

            assert_eq!(
                tracker
                    .latencies(0, Some(COMMAND_ACTION), Leg::Start)
                    .map(<[u32]>::to_vec),
                Some(vec![3])
            );
        }
    }

    mod unfinished {
        use super::*;

        fn partly_run() -> Tracker {
            let mut tracker = tracker();
            let t0 = Instant::now();
            for seq in 0..3 {
                tracker.injected(seq, 0, 0, t0);
            }
            tracker.injected(3, 1, 0, t0);
            let chat = twitch_event("~q0~");
            tracker.on_event(&chat, t0);
            let started = start("Chat Message", chat.id);
            tracker.on_event(&started, t0);
            let second = twitch_event("~q1~");
            tracker.on_event(&second, t0);
            let started_second = start("Chat Message", second.id);
            tracker.on_event(&started_second, t0);
            tracker.on_event(&done(started_second.id, "failed"), t0);
            tracker
        }

        #[test]
        fn expects_each_injection_per_action() {
            let tracker = partly_run();
            assert_eq!(
                (
                    tracker.expected(CHAT_ACTION),
                    tracker.expected(COMMAND_ACTION)
                ),
                (4, 1)
            );
        }

        #[test]
        fn counts_queued() {
            assert_eq!(partly_run().unstarted(CHAT_ACTION), 2);
        }

        #[test]
        fn counts_in_flight() {
            assert_eq!(partly_run().in_flight(CHAT_ACTION), 1);
        }

        #[test]
        fn counts_failed_outcome() {
            assert_eq!(partly_run().counts(CHAT_ACTION).failed, 1);
        }
    }

    mod skip {
        use super::*;

        #[test]
        fn counts_against_action_known_before_start() {
            let mut tracker = tracker();
            tracker.injected(0, 0, 0, Instant::now());
            tracker.learn_action_id("01CHAT".to_owned(), "Chat Message");
            let chat = twitch_event("~q0~");
            tracker.on_event(
                &core(
                    ACTION_SKIPPED,
                    json!({ "action_id": "01CHAT", "reason": "queue_pending_overflow" }),
                    chat.id,
                ),
                Instant::now(),
            );

            assert_eq!(
                tracker
                    .counts(CHAT_ACTION)
                    .skipped
                    .get("queue_pending_overflow"),
                Some(&1)
            );
            assert_eq!(tracker.unstarted(CHAT_ACTION), 0);
        }
    }

    mod untraced {
        use super::*;

        fn foreign() -> Event {
            Event::new(EventSource::Core, TimerTick::KIND, json!({}))
        }

        fn traced_tracker() -> Tracker {
            let mut tracker = tracker();
            tracker.injected(0, 0, 0, Instant::now());
            tracker
        }

        fn start_with_foreign_cause(tracker: &mut Tracker) {
            tracker.on_event(&start("Chat Message", foreign().id), Instant::now());
        }

        fn done_with_unknown_cause(tracker: &mut Tracker) {
            tracker.on_event(&done(EventId::new(), "success"), Instant::now());
        }

        fn skip_of_unknown_action(tracker: &mut Tracker) {
            tracker.on_event(
                &core(
                    ACTION_SKIPPED,
                    json!({ "action_id": "never-seen" }),
                    foreign().id,
                ),
                Instant::now(),
            );
        }

        fn reply_with_unknown_marker(tracker: &mut Tracker) {
            tracker.on_reply(Some(&json!({ "message": "thanks ~q99~" })), Instant::now());
        }

        #[rstest]
        #[case::start_with_foreign_cause(start_with_foreign_cause)]
        #[case::done_with_unknown_cause(done_with_unknown_cause)]
        #[case::skip_of_unknown_action(skip_of_unknown_action)]
        #[case::reply_with_unknown_marker(reply_with_unknown_marker)]
        fn counted(#[case] observe: fn(&mut Tracker)) {
            let mut tracker = traced_tracker();
            observe(&mut tracker);
            assert_eq!(tracker.uncorrelated, 1);
        }

        #[test]
        fn never_times_foreign_start() {
            let mut tracker = traced_tracker();
            start_with_foreign_cause(&mut tracker);
            assert!(
                tracker
                    .latencies(0, Some(CHAT_ACTION), Leg::Start)
                    .is_none()
            );
        }
    }

    mod page_drops {
        use super::*;

        #[test]
        fn count_against_page() {
            let mut tracker = Tracker::new(Vec::new(), Vec::new(), 2);
            tracker.on_frame(1, &json!({ "dropped": 40 }), Instant::now());
            tracker.on_frame(1, &json!({ "dropped": 2 }), Instant::now());

            assert_eq!(tracker.page_dropped, vec![0, 42]);
            assert_eq!(tracker.frames, vec![0, 0]);
        }
    }

    mod frames {
        use super::*;

        #[test]
        fn ignores_frame_without_marker() {
            let mut tracker = tracker();
            tracker.injected(0, 0, 0, Instant::now());
            tracker.on_frame(
                0,
                &json!({ "content": { "message": "retained" } }),
                Instant::now(),
            );

            assert_eq!(tracker.frames, vec![0]);
            assert_eq!(tracker.uncorrelated, 0);
        }
    }

    mod percentile {
        use super::*;

        #[rstest]
        #[case::p0(0.0, 10)]
        #[case::p20(20.0, 10)]
        #[case::p50(50.0, 30)]
        #[case::p95(95.0, 50)]
        #[case::p100(100.0, 50)]
        fn uses_nearest_rank(#[case] pct: f64, #[case] expected: u32) {
            assert_eq!(percentile(&[50, 10, 40, 20, 30], pct), Some(expected));
        }

        #[test]
        fn is_none_for_empty_sample() {
            assert_eq!(percentile(&[], 50.0), None);
        }
    }
}
