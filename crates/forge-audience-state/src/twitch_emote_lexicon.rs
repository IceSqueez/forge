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
