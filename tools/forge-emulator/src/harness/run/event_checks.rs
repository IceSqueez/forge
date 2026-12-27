use std::collections::HashMap;

use forge_events::Event;
use forge_types::EventId;
use tokio::time::Instant;

use super::journal::{Journal, JournalEntry, JournalView};
use super::outcome::{
    CausationEvidence, EVIDENCE_LIMIT, EventEvidence, Evidence, FailureCause, Gap, GapKind,
    JournaledEvent, NearMiss, RunClock, Verdict,
};
use crate::harness::control::Observation;
use crate::harness::scenario::{
    AbsentEvent, Causation, EventPattern, ObservedCount, ObservedEvent,
};

const CHAIN_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) from: usize,
    pub(crate) deadline: Instant,
}

#[derive(Debug, Clone)]
pub(crate) struct Assessment {
    pub(crate) verdict: Verdict,
    pub(crate) evidence: Evidence,
    pub(crate) matched: Option<JournaledEvent>,
}

pub(crate) type NamedEvents = HashMap<String, JournaledEvent>;

pub(crate) async fn observe_event(
    journal: &Journal,
    window: Window,
    expected: &ObservedEvent,
    clock: RunClock,
) -> Assessment {
    let pattern = expected.pattern();
    journal
        .wait_until(window.deadline, |view| {
            let matched = matches_in_window(&view, window, &pattern);
            match expected.count {
                ObservedCount::AtLeast(needed) => matched >= needed as usize,
                ObservedCount::Exactly(expected) => matched > expected as usize,
            }
        })
        .await;
    journal.read(|view| assess_event(&view, window, expected, clock))
}

pub(crate) async fn observe_absence(
    journal: &Journal,
    window: Window,
    absent: &AbsentEvent,
    clock: RunClock,
) -> Assessment {
    let pattern = absent.pattern();
    journal
        .wait_until(window.deadline, |view| {
            matches_in_window(&view, window, &pattern) > 0
        })
        .await;
    journal.read(|view| assess_absence(&view, window, absent, clock))
}

pub(crate) fn assess_event(
    view: &JournalView<'_>,
    window: Window,
    expected: &ObservedEvent,
    clock: RunClock,
) -> Assessment {
    let scan = scan(view, window, &expected.pattern(), clock);
    let observed = scan.matched.len();
    let closed_early = closed_before(view, window);
    let verdict = match expected.count {
        ObservedCount::AtLeast(needed) if observed >= needed as usize => Verdict::Passed,
        ObservedCount::AtLeast(needed) => scan
            .gap_cause()
            .or_else(|| closed_early.then_some(FailureCause::StreamClosed))
            .map_or(
                Verdict::Failed(FailureCause::NotObserved { needed, observed }),
                Verdict::Failed,
            ),
        ObservedCount::Exactly(expected) if observed > expected as usize => {
            Verdict::Failed(FailureCause::WrongCount { expected, observed })
        }
        ObservedCount::Exactly(expected) => match (scan.gap_cause(), closed_early) {
            (Some(gap), _) => Verdict::Failed(gap),
            (None, true) => Verdict::Failed(FailureCause::StreamClosed),
            (None, false) if observed == expected as usize => Verdict::Passed,
            (None, false) => Verdict::Failed(FailureCause::WrongCount { expected, observed }),
        },
    };
    let matched = (verdict == Verdict::Passed && expected.count.is_single())
        .then(|| scan.matched.first().cloned())
        .flatten();
    Assessment {
        verdict,
        evidence: Evidence::Events(scan.into_evidence()),
        matched,
    }
}

pub(crate) fn assess_absence(
    view: &JournalView<'_>,
    window: Window,
    absent: &AbsentEvent,
    clock: RunClock,
) -> Assessment {
    let scan = scan(view, window, &absent.pattern(), clock);
    let verdict = if !scan.matched.is_empty() {
        Verdict::Failed(FailureCause::Present {
            observed: scan.matched.len(),
        })
    } else if let Some(gap) = scan.gap_cause() {
        Verdict::Failed(gap)
    } else if closed_before(view, window) {
        Verdict::Failed(FailureCause::StreamClosed)
    } else {
        Verdict::Passed
    };
    Assessment {
        verdict,
        evidence: Evidence::Events(scan.into_evidence()),
        matched: None,
    }
}

pub(crate) fn assess_causation(
    view: &JournalView<'_>,
    named: &NamedEvents,
    causation: &Causation,
    clock: RunClock,
) -> Assessment {
    let effect = named.get(&causation.effect).cloned();
    let cause = named.get(&causation.cause).cloned();
    let chain = effect
        .as_ref()
        .map(|effect| ancestors(view, &effect.event, clock))
        .unwrap_or_default();
    let verdict = match (&effect, &cause) {
        (None, _) => Verdict::Failed(FailureCause::UnresolvedName {
            name: causation.effect.clone(),
        }),
        (_, None) => Verdict::Failed(FailureCause::UnresolvedName {
            name: causation.cause.clone(),
        }),
        (Some(effect), Some(cause)) if effect.event.caused_by == Some(cause.event.id) => {
            Verdict::Passed
        }
        (Some(effect), Some(cause)) => Verdict::Failed(FailureCause::WrongCause {
            expected: cause.event.id,
            actual: effect.event.caused_by,
        }),
    };
    Assessment {
        verdict,
        evidence: Evidence::Causation(CausationEvidence {
            effect,
            cause,
            chain,
        }),
        matched: None,
    }
}

fn ancestors(view: &JournalView<'_>, effect: &Event, clock: RunClock) -> Vec<JournaledEvent> {
    let mut chain: Vec<JournaledEvent> = Vec::new();
    let mut next = effect.caused_by;
    while let Some(id) = next {
        if chain.len() == CHAIN_DEPTH || chain.iter().any(|known| known.event.id == id) {
            break;
        }
        let Some(found) = find_event(view, id, clock) else {
            break;
        };
        next = found.event.caused_by;
        chain.push(found);
    }
    chain
}

fn find_event(view: &JournalView<'_>, id: EventId, clock: RunClock) -> Option<JournaledEvent> {
    view.entries
        .iter()
        .find_map(|entry| match &entry.observation {
            Observation::Event(event) if event.id == id => Some(journaled(entry, event, clock)),
            _ => None,
        })
}

fn journaled(entry: &JournalEntry, event: &Event, clock: RunClock) -> JournaledEvent {
    JournaledEvent {
        arrived_ms: clock.millis(entry.arrived),
        event: event.clone(),
    }
}

fn scoped<'v>(view: &JournalView<'v>, window: Window) -> &'v [JournalEntry] {
    view.entries.get(window.from..).unwrap_or_default()
}

fn matches_in_window(view: &JournalView<'_>, window: Window, pattern: &EventPattern<'_>) -> usize {
    scoped(view, window)
        .iter()
        .filter(|entry| entry.arrived <= window.deadline)
        .filter(|entry| matches!(&entry.observation, Observation::Event(event) if pattern.matches(event)))
        .count()
}

fn closed_before(view: &JournalView<'_>, window: Window) -> bool {
    view.closed_at
        .is_some_and(|closed| closed < window.deadline)
}

#[derive(Default)]
struct Scan {
    matched: Vec<JournaledEvent>,
    late: Vec<JournaledEvent>,
    near_misses: Vec<NearMiss>,
    gaps: Vec<Gap>,
}

impl Scan {
    fn gap_cause(&self) -> Option<FailureCause> {
        if self.gaps.is_empty() {
            return None;
        }
        let dropped = self
            .gaps
            .iter()
            .map(|gap| match gap.kind {
                GapKind::Dropped(count) => count,
                GapKind::Undecodable { .. } => 0,
            })
            .sum();
        let undecodable = self
            .gaps
            .iter()
            .filter(|gap| matches!(gap.kind, GapKind::Undecodable { .. }))
            .count();
        Some(FailureCause::StreamGap {
            dropped,
            undecodable,
        })
    }

    fn into_evidence(self) -> EventEvidence {
        let matched = self.matched.len();
        let mut samples = self.matched;
        samples.truncate(EVIDENCE_LIMIT);
        let mut late = self.late;
        late.truncate(EVIDENCE_LIMIT);
        EventEvidence {
            matched,
            samples,
            late,
            near_misses: self.near_misses,
            gaps: self.gaps,
        }
    }
}

fn scan(
    view: &JournalView<'_>,
    window: Window,
    pattern: &EventPattern<'_>,
    clock: RunClock,
) -> Scan {
    let mut scan = Scan::default();
    for entry in scoped(view, window) {
        let arrived_ms = clock.millis(entry.arrived);
        match &entry.observation {
            Observation::Event(event) if pattern.matches(event) => {
                let found = journaled(entry, event, clock);
                if entry.arrived <= window.deadline {
                    scan.matched.push(found);
                } else {
                    scan.late.push(found);
                }
            }
            Observation::Event(event) if event.kind == pattern.kind => {
                if scan.near_misses.len() < EVIDENCE_LIMIT {
                    scan.near_misses.push(NearMiss {
                        event: journaled(entry, event, clock),
                        mismatched: mismatches(pattern, event),
                    });
                }
            }
            Observation::Event(_) => {}
            Observation::Dropped(count) => scan.gaps.push(Gap {
                arrived_ms,
                kind: GapKind::Dropped(*count),
            }),
            Observation::Undecodable { frame, reason } => scan.gaps.push(Gap {
                arrived_ms,
                kind: GapKind::Undecodable {
                    frame: frame.clone(),
                    reason: reason.clone(),
                },
            }),
        }
    }
    scan
}

fn mismatches(pattern: &EventPattern<'_>, event: &Event) -> Vec<String> {
    let source = pattern
        .source
        .filter(|source| *source != event.source)
        .map(|_| "source".to_owned());
    let payload = pattern
        .payload
        .0
        .iter()
        .filter(|(pointer, matcher)| !matcher.matches(event.payload.pointer(pointer)))
        .map(|(pointer, _)| pointer.clone());
    source.into_iter().chain(payload).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_events::EventSource;
    use serde_json::{Value, json};

    use super::*;
    use rstest::rstest;

    const WINDOW_MS: u64 = 1_000;

    fn chat(text: &str) -> Observation {
        Observation::Event(Event::new(
            EventSource::Twitch,
            "chat.message",
            json!({ "message": text, "user": { "login": "alice" } }),
        ))
    }

    fn dropped(count: u64) -> Observation {
        Observation::Dropped(count)
    }

    fn garbled() -> Observation {
        Observation::Undecodable {
            frame: "{".to_owned(),
            reason: "EOF".to_owned(),
        }
    }

    fn observed(spec: Value) -> ObservedEvent {
        serde_json::from_value(spec).unwrap()
    }

    fn absent(spec: Value) -> AbsentEvent {
        serde_json::from_value(spec).unwrap()
    }

    fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    struct Timeline {
        base: Instant,
        entries: Vec<JournalEntry>,
        closed_at: Option<Instant>,
    }

    impl Timeline {
        fn new(entries: Vec<(u64, Observation)>) -> Self {
            let base = Instant::now();
            Self {
                base,
                entries: entries
                    .into_iter()
                    .map(|(offset, observation)| JournalEntry {
                        arrived: base + ms(offset),
                        observation,
                    })
                    .collect(),
                closed_at: None,
            }
        }

        fn closed_at(mut self, offset: u64) -> Self {
            self.closed_at = Some(self.base + ms(offset));
            self
        }

        fn view(&self) -> JournalView<'_> {
            JournalView {
                entries: &self.entries,
                closed_at: self.closed_at,
            }
        }

        fn window(&self, from: usize) -> Window {
            Window {
                from,
                deadline: self.base + ms(WINDOW_MS),
            }
        }

        fn clock(&self) -> RunClock {
            RunClock::starting_now()
        }
    }

    fn chat_expectation(count: Value) -> ObservedEvent {
        observed(json!({
            "source": "twitch",
            "kind": "chat.message",
            "payload": { "/message": { "equals": "!ping" } },
            "count": count,
            "within_ms": WINDOW_MS,
        }))
    }

    fn assessed(timeline: &Timeline, from: usize, expected: &ObservedEvent) -> Assessment {
        assess_event(
            &timeline.view(),
            timeline.window(from),
            expected,
            timeline.clock(),
        )
    }

    fn event_with_cause(kind: &str, caused_by: Option<EventId>) -> Event {
        let mut event = Event::new(EventSource::Core, kind, json!({}));
        event.caused_by = caused_by;
        event
    }

    fn named(pairs: &[(&str, &Event)]) -> NamedEvents {
        pairs
            .iter()
            .map(|(name, event)| {
                (
                    (*name).to_owned(),
                    JournaledEvent {
                        arrived_ms: 0,
                        event: (*event).clone(),
                    },
                )
            })
            .collect()
    }

    fn record_after(journal: &Journal, delay: Duration, observation: Observation) {
        let journal = journal.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            journal.record(observation);
        });
    }

    fn live_window(journal: &Journal, started: Instant) -> Window {
        Window {
            from: journal.len(),
            deadline: started + ms(WINDOW_MS),
        }
    }

    fn first_event_id(timeline: &Timeline) -> EventId {
        match &timeline.entries[0].observation {
            Observation::Event(event) => event.id,
            other => panic!("{other:?}"),
        }
    }

    mod at_least {
        use super::*;

        #[rstest]
        #[case::match_at_deadline(1, Timeline::new(vec![(WINDOW_MS, chat("!ping"))]), 0, Verdict::Passed)]
        #[case::match_one_millisecond_late(
            1,
            Timeline::new(vec![(WINDOW_MS + 1, chat("!ping"))]),
            0,
            Verdict::Failed(FailureCause::NotObserved { needed: 1, observed: 0 })
        )]
        #[case::one_match_short(
            2,
            Timeline::new(vec![(10, chat("!ping"))]),
            0,
            Verdict::Failed(FailureCause::NotObserved { needed: 2, observed: 1 })
        )]
        #[case::match_from_earlier_step(
            1,
            Timeline::new(vec![(10, chat("!ping")), (20, chat("other"))]),
            1,
            Verdict::Failed(FailureCause::NotObserved { needed: 1, observed: 0 })
        )]
        #[case::drop_without_match(
            1,
            Timeline::new(vec![(10, dropped(3))]),
            0,
            Verdict::Failed(FailureCause::StreamGap { dropped: 3, undecodable: 0 })
        )]
        #[case::drop_before_arrived_match(
            1,
            Timeline::new(vec![(10, dropped(3)), (20, chat("!ping"))]),
            0,
            Verdict::Passed
        )]
        #[case::closed_before_deadline(
            1,
            Timeline::new(vec![]).closed_at(100),
            0,
            Verdict::Failed(FailureCause::StreamClosed)
        )]
        fn verdict(
            #[case] needed: u32,
            #[case] timeline: Timeline,
            #[case] from: usize,
            #[case] expected: Verdict,
        ) {
            let expectation = chat_expectation(json!({ "at_least": needed }));
            assert_eq!(assessed(&timeline, from, &expectation).verdict, expected);
        }

        #[test]
        fn names_first_match_on_single_count() {
            let timeline = Timeline::new(vec![(10, chat("!ping")), (20, chat("!ping"))]);
            let assessment = assessed(&timeline, 0, &chat_expectation(json!({ "at_least": 1 })));
            assert_eq!(
                assessment.matched.map(|found| found.event.id),
                Some(first_event_id(&timeline))
            );
        }

        #[tokio::test(start_paused = true)]
        async fn returns_as_soon_as_count_is_reached() {
            let journal = Journal::new();
            let started = Instant::now();
            let window = live_window(&journal, started);
            record_after(&journal, ms(10), chat("!ping"));

            let assessment = observe_event(
                &journal,
                window,
                &chat_expectation(json!({ "at_least": 1 })),
                RunClock::starting_now(),
            )
            .await;

            assert_eq!(assessment.verdict, Verdict::Passed);
            assert!(
                started.elapsed() < ms(WINDOW_MS),
                "waited {:?}",
                started.elapsed()
            );
        }
    }

    mod exactly {
        use super::*;

        #[rstest]
        #[case::exact_count(
            Timeline::new(vec![(10, chat("!ping")), (WINDOW_MS, chat("!ping"))]),
            Verdict::Passed
        )]
        #[case::one_too_many(
            Timeline::new(vec![(10, chat("!ping")), (20, chat("!ping")), (30, chat("!ping"))]),
            Verdict::Failed(FailureCause::WrongCount { expected: 2, observed: 3 })
        )]
        #[case::one_too_few(
            Timeline::new(vec![(10, chat("!ping"))]),
            Verdict::Failed(FailureCause::WrongCount { expected: 2, observed: 1 })
        )]
        #[case::extra_match_after_deadline(
            Timeline::new(vec![
                (10, chat("!ping")),
                (20, chat("!ping")),
                (WINDOW_MS + 1, chat("!ping")),
            ]),
            Verdict::Passed
        )]
        #[case::garbled_frame(
            Timeline::new(vec![(10, chat("!ping")), (15, garbled()), (20, chat("!ping"))]),
            Verdict::Failed(FailureCause::StreamGap { dropped: 0, undecodable: 1 })
        )]
        #[case::drop_notice_after_deadline(
            Timeline::new(vec![
                (10, chat("!ping")),
                (20, chat("!ping")),
                (WINDOW_MS + 5, dropped(1)),
            ]),
            Verdict::Failed(FailureCause::StreamGap { dropped: 1, undecodable: 0 })
        )]
        #[case::surplus_across_drop(
            Timeline::new(vec![
                (10, chat("!ping")),
                (20, dropped(4)),
                (30, chat("!ping")),
                (40, chat("!ping")),
            ]),
            Verdict::Failed(FailureCause::WrongCount { expected: 2, observed: 3 })
        )]
        #[case::closed_inside_window(
            Timeline::new(vec![(10, chat("!ping")), (20, chat("!ping"))]).closed_at(500),
            Verdict::Failed(FailureCause::StreamClosed)
        )]
        #[case::closed_after_window(
            Timeline::new(vec![(10, chat("!ping")), (20, chat("!ping"))]).closed_at(WINDOW_MS + 1),
            Verdict::Passed
        )]
        fn verdict(#[case] timeline: Timeline, #[case] expected: Verdict) {
            let expectation = chat_expectation(json!({ "exactly": 2 }));
            assert_eq!(assessed(&timeline, 0, &expectation).verdict, expected);
        }

        #[tokio::test(start_paused = true)]
        async fn waits_out_full_window() {
            let journal = Journal::new();
            let started = Instant::now();
            let window = live_window(&journal, started);
            journal.record(chat("!ping"));

            let assessment = observe_event(
                &journal,
                window,
                &chat_expectation(json!({ "exactly": 1 })),
                RunClock::starting_now(),
            )
            .await;

            assert_eq!(assessment.verdict, Verdict::Passed);
            assert!(
                started.elapsed() >= ms(WINDOW_MS),
                "waited {:?}",
                started.elapsed()
            );
        }

        #[tokio::test(start_paused = true)]
        async fn fails_on_surplus_match_before_deadline() {
            let journal = Journal::new();
            let window = live_window(&journal, Instant::now());
            journal.record(chat("!ping"));
            record_after(&journal, ms(WINDOW_MS - 1), chat("!ping"));

            let assessment = observe_event(
                &journal,
                window,
                &chat_expectation(json!({ "exactly": 1 })),
                RunClock::starting_now(),
            )
            .await;

            assert_eq!(
                assessment.verdict,
                Verdict::Failed(FailureCause::WrongCount {
                    expected: 1,
                    observed: 2
                })
            );
        }
    }

    mod failed_match {
        use super::*;

        fn failed_evidence() -> EventEvidence {
            let wrong_source = Observation::Event(Event::new(
                EventSource::Kick,
                "chat.message",
                json!({ "message": "!ping" }),
            ));
            let other_kind = Observation::Event(Event::new(
                EventSource::Twitch,
                "command.matched",
                json!({ "message": "!ping" }),
            ));
            let timeline = Timeline::new(vec![
                (10, chat("!pong")),
                (20, wrong_source),
                (30, other_kind),
                (WINDOW_MS + 50, chat("!ping")),
            ]);
            let assessment = assessed(&timeline, 0, &chat_expectation(json!({ "at_least": 1 })));
            let Evidence::Events(evidence) = assessment.evidence else {
                panic!("event evidence expected");
            };
            evidence
        }

        #[test]
        fn reports_late_matches() {
            assert_eq!(failed_evidence().late.len(), 1);
        }

        #[test]
        fn reports_near_misses_with_mismatches() {
            let mismatches: Vec<Vec<String>> = failed_evidence()
                .near_misses
                .iter()
                .map(|miss| miss.mismatched.clone())
                .collect();
            assert_eq!(
                mismatches,
                [vec!["/message".to_owned()], vec!["source".to_owned()]]
            );
        }
    }

    mod absence {
        use super::*;

        #[rstest]
        #[case::nothing_observed(Timeline::new(vec![(10, chat("other"))]), 0, Verdict::Passed)]
        #[case::match_inside_window(
            Timeline::new(vec![(WINDOW_MS, chat("!ping"))]),
            0,
            Verdict::Failed(FailureCause::Present { observed: 1 })
        )]
        #[case::match_after_window(
            Timeline::new(vec![(WINDOW_MS + 1, chat("!ping"))]),
            0,
            Verdict::Passed
        )]
        #[case::match_from_earlier_step(Timeline::new(vec![(10, chat("!ping"))]), 1, Verdict::Passed)]
        #[case::dropped_events(
            Timeline::new(vec![(10, dropped(2))]),
            0,
            Verdict::Failed(FailureCause::StreamGap { dropped: 2, undecodable: 0 })
        )]
        #[case::closed_inside_window(
            Timeline::new(vec![]).closed_at(10),
            0,
            Verdict::Failed(FailureCause::StreamClosed)
        )]
        fn verdict(#[case] timeline: Timeline, #[case] from: usize, #[case] expected: Verdict) {
            let pattern = absent(json!({
                "kind": "chat.message",
                "payload": { "/message": { "equals": "!ping" } },
                "window_ms": WINDOW_MS,
            }));
            let assessment = assess_absence(
                &timeline.view(),
                timeline.window(from),
                &pattern,
                timeline.clock(),
            );
            assert_eq!(assessment.verdict, expected);
        }

        #[tokio::test(start_paused = true)]
        async fn waits_out_full_window() {
            let journal = Journal::new();
            let started = Instant::now();
            let pattern = absent(json!({ "kind": "trigger.blocked", "window_ms": WINDOW_MS }));

            let assessment = observe_absence(
                &journal,
                live_window(&journal, started),
                &pattern,
                RunClock::starting_now(),
            )
            .await;

            assert_eq!(assessment.verdict, Verdict::Passed);
            assert!(
                started.elapsed() >= ms(WINDOW_MS),
                "waited {:?}",
                started.elapsed()
            );
        }

        #[tokio::test(start_paused = true)]
        async fn fails_on_match_in_last_millisecond() {
            let journal = Journal::new();
            let window = live_window(&journal, Instant::now());
            let pattern = absent(json!({ "kind": "chat.message", "window_ms": WINDOW_MS }));
            record_after(&journal, ms(WINDOW_MS - 1), chat("late"));

            let assessment =
                observe_absence(&journal, window, &pattern, RunClock::starting_now()).await;

            assert_eq!(
                assessment.verdict,
                Verdict::Failed(FailureCause::Present { observed: 1 })
            );
        }
    }

    mod causation {
        use super::*;

        struct Chain {
            chat: Event,
            matched: Event,
            names: NamedEvents,
        }

        fn chain() -> Chain {
            let chat = event_with_cause("chat.message", None);
            let matched = event_with_cause("command.matched", Some(chat.id));
            let started = event_with_cause("action.start", Some(matched.id));
            let uncaused = event_with_cause("action.start", None);
            let names = named(&[
                ("chat", &chat),
                ("matched", &matched),
                ("started", &started),
                ("uncaused", &uncaused),
            ]);
            Chain {
                chat,
                matched,
                names,
            }
        }

        fn verdict_of(chain: &Chain, effect: &str, cause: &str) -> Verdict {
            let causation = Causation {
                effect: effect.to_owned(),
                cause: cause.to_owned(),
            };
            let timeline = Timeline::new(vec![]);
            assess_causation(&timeline.view(), &chain.names, &causation, timeline.clock()).verdict
        }

        #[test]
        fn passes_on_direct_cause() {
            assert_eq!(verdict_of(&chain(), "matched", "chat"), Verdict::Passed);
        }

        #[test]
        fn fails_on_indirect_cause() {
            let chain = chain();
            assert_eq!(
                verdict_of(&chain, "started", "chat"),
                Verdict::Failed(FailureCause::WrongCause {
                    expected: chain.chat.id,
                    actual: Some(chain.matched.id),
                })
            );
        }

        #[test]
        fn fails_on_uncaused_effect() {
            let chain = chain();
            assert_eq!(
                verdict_of(&chain, "uncaused", "chat"),
                Verdict::Failed(FailureCause::WrongCause {
                    expected: chain.chat.id,
                    actual: None,
                })
            );
        }

        #[rstest]
        #[case::effect("missing", "chat")]
        #[case::cause("matched", "missing")]
        fn fails_on_unresolved_name(#[case] effect: &str, #[case] cause: &str) {
            assert_eq!(
                verdict_of(&chain(), effect, cause),
                Verdict::Failed(FailureCause::UnresolvedName {
                    name: "missing".to_owned(),
                })
            );
        }

        #[test]
        fn evidence_lists_ancestors_nearest_first() {
            let chat = event_with_cause("chat.message", None);
            let matched = event_with_cause("command.matched", Some(chat.id));
            let started = event_with_cause("action.start", Some(matched.id));
            let timeline = Timeline::new(vec![
                (10, Observation::Event(chat.clone())),
                (20, Observation::Event(matched.clone())),
                (30, Observation::Event(started.clone())),
            ]);
            let names = named(&[("started", &started), ("chat", &chat)]);
            let causation = Causation {
                effect: "started".to_owned(),
                cause: "chat".to_owned(),
            };
            let assessment =
                assess_causation(&timeline.view(), &names, &causation, timeline.clock());

            let Evidence::Causation(evidence) = assessment.evidence else {
                panic!("causation evidence expected");
            };
            let chain: Vec<EventId> = evidence.chain.iter().map(|link| link.event.id).collect();
            assert_eq!(chain, [matched.id, chat.id]);
        }
    }

    mod observe {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn ends_wait_as_closed_stream_when_journal_closes() {
            let journal = Journal::new();
            let started = Instant::now();
            let window = live_window(&journal, started);
            let closer = journal.clone();
            tokio::spawn(async move {
                tokio::time::sleep(ms(10)).await;
                closer.close();
            });

            let assessment = observe_event(
                &journal,
                window,
                &chat_expectation(json!({ "at_least": 1 })),
                RunClock::starting_now(),
            )
            .await;

            assert_eq!(
                assessment.verdict,
                Verdict::Failed(FailureCause::StreamClosed)
            );
            assert!(
                started.elapsed() < ms(WINDOW_MS),
                "waited {:?}",
                started.elapsed()
            );
        }
    }
}
