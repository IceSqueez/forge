use forge_types::RecoverMutex;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use forge_events::{Event, EventSource};
use forge_net::TaskOwner;
use forge_registry::chat_emote_codes;

use forge_bus::EventBus;
use forge_events::Delivery;

const TWITCH_EMOTE_LEXICON: &str = "twitch_emote_lexicon";

pub(crate) const LEARNED_TWITCH_EMOTE_CAPACITY: usize = 4096;
const MAX_SIGHTINGS: usize = 2 * LEARNED_TWITCH_EMOTE_CAPACITY;

#[derive(Default)]
struct LearnedCodes {
    sightings: VecDeque<(u64, String)>,
    last_seen: HashMap<String, u64>,
    next_sighting: u64,
}

impl LearnedCodes {
    fn learn(&mut self, code: String) {
        let sighting = self.next_sighting;
        self.next_sighting += 1;
        self.last_seen.insert(code.clone(), sighting);
        self.sightings.push_back((sighting, code));
        while self.last_seen.len() > LEARNED_TWITCH_EMOTE_CAPACITY {
            let Some((sighting, code)) = self.sightings.pop_front() else {
                break;
            };
            if self.is_latest(sighting, &code) {
                self.last_seen.remove(&code);
            }
        }
        if self.sightings.len() > MAX_SIGHTINGS {
            let last_seen = &self.last_seen;
            self.sightings
                .retain(|(sighting, code)| last_seen.get(code) == Some(sighting));
        }
    }

    fn is_latest(&self, sighting: u64, code: &str) -> bool {
        self.last_seen.get(code) == Some(&sighting)
    }

    fn knows(&self, code: &str) -> bool {
        self.last_seen.contains_key(code)
    }
}

#[derive(Clone, Default)]
pub struct TwitchEmoteLexicon(Arc<Mutex<LearnedCodes>>);

impl TwitchEmoteLexicon {
    pub fn learn_from(&self, event: &Event) {
        if event.source != EventSource::Twitch {
            return;
        }
        let codes = chat_emote_codes(event);
        if codes.is_empty() {
            return;
        }
        let mut learned = self.learned();
        for code in codes {
            learned.learn(code);
        }
    }

    pub fn codes_in(&self, text: &str) -> Vec<String> {
        let learned = self.learned();
        let mut found: Vec<String> = Vec::new();
        for word in text.split_whitespace() {
            if learned.knows(word) && !found.iter().any(|code| code == word) {
                found.push(word.to_owned());
            }
        }
        found
    }

    fn learned(&self) -> MutexGuard<'_, LearnedCodes> {
        self.0.lock_recover()
    }
}

pub fn spawn_twitch_emote_learning(bus: &EventBus, lexicon: TwitchEmoteLexicon, tasks: &TaskOwner) {
    let mut events = bus.subscribe_observer(TWITCH_EMOTE_LEXICON);
    tasks.spawn_until_stopped(async move {
        loop {
            match events.next().await {
                Delivery::Event(event) => lexicon.learn_from(&event),
                Delivery::Skipped(_) => continue,
                Delivery::Closed => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_types::ChatPayload;
    use rstest::rstest;
    use serde_json::json;

    use super::*;
    use forge_bus::NullEventLogRepo;

    const HANG_GUARD: Duration = Duration::from_secs(30);

    fn chat_event(source: EventSource, codes: &[String]) -> Event {
        let segments: Vec<serde_json::Value> = codes
            .iter()
            .map(|code| json!({ "type": "emote", "id": "1", "name": code }))
            .collect();
        Event::new(
            source,
            "chat.message",
            json!({
                (ChatPayload::KEY): {
                    "platform_msg_id": "m-1",
                    "author": "NovaFox",
                    "author_color": null,
                    "segments": segments,
                    "badges": [],
                    "is_event": false,
                    "event_detail": null,
                }
            }),
        )
    }

    fn owned(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|code| (*code).to_owned()).collect()
    }

    fn code(n: usize) -> String {
        format!("emote{n}")
    }

    fn learned_from_twitch(codes: &[String]) -> TwitchEmoteLexicon {
        let lexicon = TwitchEmoteLexicon::default();
        lexicon.learn_from(&chat_event(EventSource::Twitch, codes));
        lexicon
    }

    fn knows(lexicon: &TwitchEmoteLexicon, code: &str) -> bool {
        !lexicon.codes_in(code).is_empty()
    }

    #[rstest]
    #[case::twitch(EventSource::Twitch, owned(&["LUL"]))]
    #[case::kick(EventSource::Kick, vec![])]
    #[case::youtube(EventSource::YouTube, vec![])]
    fn learns_codes_only_from_twitch_chat(
        #[case] source: EventSource,
        #[case] expected: Vec<String>,
    ) {
        let lexicon = TwitchEmoteLexicon::default();
        lexicon.learn_from(&chat_event(source, &owned(&["LUL"])));

        assert_eq!(lexicon.codes_in("LUL hi"), expected);
    }

    mod capacity {
        use super::*;

        #[rstest]
        #[case::at_capacity(LEARNED_TWITCH_EMOTE_CAPACITY, true)]
        #[case::one_over(LEARNED_TWITCH_EMOTE_CAPACITY + 1, false)]
        fn forgets_oldest_code_only_past_capacity(
            #[case] learned: usize,
            #[case] oldest_kept: bool,
        ) {
            let codes: Vec<String> = (0..learned).map(code).collect();

            let lexicon = learned_from_twitch(&codes);

            assert_eq!(
                (
                    knows(&lexicon, &code(0)),
                    knows(&lexicon, &code(1)),
                    knows(&lexicon, &code(learned - 1))
                ),
                (oldest_kept, true, true)
            );
        }

        #[test]
        fn seen_again_code_becomes_most_recent() {
            let mut codes: Vec<String> = (0..LEARNED_TWITCH_EMOTE_CAPACITY).map(code).collect();
            codes.push(code(0));
            codes.push("NewEmote".to_owned());

            let lexicon = learned_from_twitch(&codes);

            assert_eq!(
                (
                    knows(&lexicon, &code(0)),
                    knows(&lexicon, &code(1)),
                    knows(&lexicon, "NewEmote")
                ),
                (true, false, true)
            );
        }
    }

    #[test]
    fn codes_in_matches_whole_words_once_each_in_first_seen_order() {
        let lexicon = learned_from_twitch(&owned(&["LUL", "Kappa"]));

        assert_eq!(
            lexicon.codes_in("LULW Kappa lul LUL! LUL\u{3000}Kappa LUL"),
            owned(&["Kappa", "LUL"])
        );
    }

    mod learning_task {
        use super::*;

        async fn learned_once() -> (TwitchEmoteLexicon, TaskOwner) {
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let lexicon = TwitchEmoteLexicon::default();
            let tasks = TaskOwner::new();
            spawn_twitch_emote_learning(&bus, lexicon.clone(), &tasks);

            bus.publish(chat_event(EventSource::Twitch, &owned(&["LUL"])));
            let learned = tokio::time::timeout(HANG_GUARD, async {
                while lexicon.codes_in("LUL hi").is_empty() {
                    tokio::task::yield_now().await;
                }
            })
            .await;
            assert!(learned.is_ok(), "the task never learned the published code");
            (lexicon, tasks)
        }

        #[tokio::test]
        async fn learns_from_bus() {
            let (lexicon, _tasks) = learned_once().await;

            assert_eq!(lexicon.codes_in("LUL hi"), owned(&["LUL"]));
        }

        #[tokio::test]
        async fn drains_on_shutdown() {
            let (_lexicon, tasks) = learned_once().await;

            let stopped = tasks.shutdown(HANG_GUARD).await;

            assert_eq!(stopped, forge_net::TaskShutdown::Drained);
        }
    }
}
