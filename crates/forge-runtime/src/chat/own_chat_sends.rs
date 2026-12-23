use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use forge_events::SenderRole;
use forge_types::{ChatSegment, EventId, PlatformId};
use tokio::time::Instant;

use crate::chat::chat_fingerprint::{segments_fingerprint, text_fingerprint};

const ECHO_WINDOW: Duration = Duration::from_secs(300);
const UNSETTLED_ECHO_GRACE: Duration = Duration::from_secs(30);
const PENDING_SENDS_PER_PLATFORM: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EchoVerdict {
    Claimed,
    Possible,
    Unrelated,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct EchoSpeaker {
    pub(crate) streamer: bool,
    pub(crate) bot: bool,
}

impl EchoSpeaker {
    fn is_sending_identity(self) -> bool {
        self.streamer || self.bot
    }

    fn may_have_sent(self, sender: Option<SenderRole>) -> bool {
        match sender {
            None => self.is_sending_identity(),
            Some(SenderRole::Streamer) => self.streamer,
            Some(SenderRole::Bot) => self.bot,
        }
    }
}

pub(crate) struct ChatLine<'a> {
    pub(crate) message_id: &'a str,
    pub(crate) segments: &'a [ChatSegment],
    pub(crate) speaker: EchoSpeaker,
}

enum SendState {
    InFlight,
    Delivered { message_id: Option<String> },
    Unconfirmed,
}

struct PendingSend {
    origin: EventId,
    recorded_at: Instant,
    settled_at: Instant,
    fingerprint: String,
    sender: Option<SenderRole>,
    state: SendState,
}

impl PendingSend {
    fn has_message_id(&self, message_id: &str) -> bool {
        !message_id.is_empty()
            && matches!(&self.state, SendState::Delivered { message_id: Some(id) } if id == message_id)
    }

    fn ruled_out_by_message_id(&self, trusts_echo_ids: bool) -> bool {
        trusts_echo_ids
            && matches!(
                self.state,
                SendState::Delivered {
                    message_id: Some(_)
                }
            )
    }

    fn unsettled_at(&self, now: Instant, trusts_echo_ids: bool) -> bool {
        if self.ruled_out_by_message_id(trusts_echo_ids) {
            return false;
        }
        now.saturating_duration_since(self.settled_at) <= UNSETTLED_ECHO_GRACE
    }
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
        sender: Option<SenderRole>,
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
            recorded_at: now,
            settled_at: now,
            fingerprint,
            sender,
            state: SendState::InFlight,
        });
    }

    pub(crate) fn delivered(
        &mut self,
        platform: PlatformId,
        origin: EventId,
        message_id: Option<String>,
        sender: Option<SenderRole>,
        now: Instant,
    ) {
        if let Some(send) = self.find(platform, origin) {
            send.state = SendState::Delivered { message_id };
            send.sender = sender.or(send.sender);
            send.settled_at = now;
        }
    }

    pub(crate) fn unconfirmed(&mut self, platform: PlatformId, origin: EventId, now: Instant) {
        if let Some(send) = self.find(platform, origin) {
            send.state = SendState::Unconfirmed;
            send.settled_at = now;
        }
    }

    pub(crate) fn abandon(&mut self, platform: PlatformId, origin: EventId) {
        let Some(pending) = self.pending.get_mut(&platform) else {
            return;
        };
        pending.retain(|send| send.origin != origin);
    }

    pub(crate) fn judge(
        &mut self,
        platform: PlatformId,
        line: &ChatLine<'_>,
        now: Instant,
    ) -> EchoVerdict {
        let trusts_echo_ids = echo_reuses_sent_message_id(platform);
        let pending = self.fresh(platform, now);
        if pending.is_empty() {
            return EchoVerdict::Unrelated;
        }
        if let Some(position) = pending
            .iter()
            .position(|send| send.has_message_id(line.message_id))
        {
            pending.remove(position);
            return EchoVerdict::Claimed;
        }
        let fingerprint = segments_fingerprint(line.segments);
        let same_text = |send: &PendingSend| {
            send.fingerprint == fingerprint && !send.ruled_out_by_message_id(trusts_echo_ids)
        };
        if let Some(position) = pending
            .iter()
            .position(|send| same_text(send) && line.speaker.may_have_sent(send.sender))
        {
            pending.remove(position);
            return EchoVerdict::Claimed;
        }
        let resembles_a_send = pending.iter().any(same_text);
        let awaits_an_echo = pending.iter().any(|send| {
            line.speaker.may_have_sent(send.sender) && send.unsettled_at(now, trusts_echo_ids)
        });
        if resembles_a_send || awaits_an_echo {
            EchoVerdict::Possible
        } else {
            EchoVerdict::Unrelated
        }
    }

    fn find(&mut self, platform: PlatformId, origin: EventId) -> Option<&mut PendingSend> {
        self.pending
            .get_mut(&platform)?
            .iter_mut()
            .find(|send| send.origin == origin)
    }

    fn fresh(&mut self, platform: PlatformId, now: Instant) -> &mut VecDeque<PendingSend> {
        let pending = self.pending.entry(platform).or_default();
        pending.retain(|send| now.saturating_duration_since(send.recorded_at) <= ECHO_WINDOW);
        pending
    }
}

fn echo_reuses_sent_message_id(platform: PlatformId) -> bool {
    match platform {
        PlatformId::Twitch | PlatformId::YouTube => true,
        PlatformId::Kick => false,
    }
}
