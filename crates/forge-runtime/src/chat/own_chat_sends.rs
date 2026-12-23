use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use forge_types::{ChatSegment, EventId, PlatformId};
use tokio::time::Instant;

use crate::chat::chat_fingerprint::{segments_fingerprint, text_fingerprint};

const ECHO_WINDOW: Duration = Duration::from_secs(300);
const PENDING_SENDS_PER_PLATFORM: usize = 256;

struct PendingSend {
    origin: EventId,
    at: Instant,
    fingerprint: String,
}

#[derive(Default)]
pub(crate) struct OwnChatSends {
    pending: HashMap<PlatformId, VecDeque<PendingSend>>,
}

impl OwnChatSends {
    pub(crate) fn record(
        &mut self,
        platform: PlatformId,
        origin: EventId,
        message: &str,
        now: Instant,
    ) {
        let fingerprint = text_fingerprint(message);
        if fingerprint.is_empty() {
            return;
        }
        let pending = self.fresh(platform, now);
        if pending.len() >= PENDING_SENDS_PER_PLATFORM {
            pending.pop_front();
        }
        pending.push_back(PendingSend {
            origin,
            at: now,
            fingerprint,
        });
    }

    pub(crate) fn abandon(&mut self, platform: PlatformId, origin: EventId) {
        let Some(pending) = self.pending.get_mut(&platform) else {
            return;
        };
        if let Some(position) = pending.iter().position(|send| send.origin == origin) {
            pending.remove(position);
        }
    }

    pub(crate) fn claim_matching_or_oldest(
        &mut self,
        platform: PlatformId,
        segments: &[ChatSegment],
        now: Instant,
    ) -> bool {
        let pending = self.fresh(platform, now);
        if pending.is_empty() {
            return false;
        }
        let fingerprint = segments_fingerprint(segments);
        let position = pending
            .iter()
            .position(|send| send.fingerprint == fingerprint)
            .unwrap_or_default();
        pending.remove(position).is_some()
    }

    fn fresh(&mut self, platform: PlatformId, now: Instant) -> &mut VecDeque<PendingSend> {
        let pending = self.pending.entry(platform).or_default();
        pending.retain(|send| now.saturating_duration_since(send.at) <= ECHO_WINDOW);
        pending
    }
}
