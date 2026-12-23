use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use forge_types::{PlatformId, UnifiedChatRow};

use crate::chat_fingerprint::{segments_fingerprint, text_fingerprint};

const ECHO_WINDOW: Duration = Duration::from_secs(60);
const TRACKED_MESSAGES_PER_SOURCE: usize = 64;

struct Seen {
    at: Instant,
    fingerprint: String,
}

#[derive(Default)]
struct SourceLedger {
    sent_awaiting_echo: VecDeque<Seen>,
    counted_rows: VecDeque<Seen>,
    uncounted_rows: VecDeque<Seen>,
}

#[derive(Default)]
pub struct OwnChatEchoes {
    ledgers: HashMap<PlatformId, SourceLedger>,
}

impl OwnChatEchoes {
    pub fn record_sent(
        &mut self,
        source: PlatformId,
        message: &str,
        now: Instant,
    ) -> Option<Instant> {
        let fingerprint = text_fingerprint(message);
        if fingerprint.is_empty() {
            return None;
        }
        let ledger = self.ledger(source, now);
        if take_match(&mut ledger.uncounted_rows, &fingerprint).is_some() {
            return None;
        }
        if let Some(counted_at) = take_match(&mut ledger.counted_rows, &fingerprint) {
            return Some(counted_at);
        }
        push_bounded(
            &mut ledger.sent_awaiting_echo,
            Seen {
                at: now,
                fingerprint,
            },
        );
        None
    }

    pub fn is_own_echo(&mut self, row: &UnifiedChatRow, now: Instant) -> bool {
        let fingerprint = row_fingerprint(row);
        let ledger = self.ledger(row.source, now);
        if take_match(&mut ledger.sent_awaiting_echo, &fingerprint).is_some() {
            return true;
        }
        push_bounded(
            &mut ledger.counted_rows,
            Seen {
                at: now,
                fingerprint,
            },
        );
        false
    }

    pub fn note_uncounted_row(&mut self, row: &UnifiedChatRow, now: Instant) {
        let fingerprint = row_fingerprint(row);
        if fingerprint.is_empty() {
            return;
        }
        let ledger = self.ledger(row.source, now);
        if take_match(&mut ledger.sent_awaiting_echo, &fingerprint).is_some() {
            return;
        }
        push_bounded(
            &mut ledger.uncounted_rows,
            Seen {
                at: now,
                fingerprint,
            },
        );
    }

    fn ledger(&mut self, source: PlatformId, now: Instant) -> &mut SourceLedger {
        let ledger = self.ledgers.entry(source).or_default();
        let fresh = |seen: &Seen| now.saturating_duration_since(seen.at) <= ECHO_WINDOW;
        ledger.sent_awaiting_echo.retain(fresh);
        ledger.counted_rows.retain(fresh);
        ledger.uncounted_rows.retain(fresh);
        ledger
    }
}

fn take_match(seen: &mut VecDeque<Seen>, fingerprint: &str) -> Option<Instant> {
    let position = seen
        .iter()
        .position(|entry| entry.fingerprint == fingerprint)?;
    seen.remove(position).map(|entry| entry.at)
}

fn push_bounded(seen: &mut VecDeque<Seen>, entry: Seen) {
    if seen.len() >= TRACKED_MESSAGES_PER_SOURCE {
        seen.pop_front();
    }
    seen.push_back(entry);
}

fn row_fingerprint(row: &UnifiedChatRow) -> String {
    segments_fingerprint(&row.body_segments)
}
