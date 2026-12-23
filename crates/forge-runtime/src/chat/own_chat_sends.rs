use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use forge_events::SenderRole;
use forge_net::DEFAULT_BACKOFF_CAP;
use forge_types::{ChatSegment, EventId, PlatformId};
use tokio::time::Instant;

use crate::chat::chat_fingerprint::{segments_fingerprint, text_fingerprint};

const ECHO_WINDOW: Duration = Duration::from_secs(300);
const LINK_LOSS_DETECTION: Duration = Duration::from_secs(20);
const RECONNECT_HANDSHAKE: Duration = Duration::from_secs(25);
const LONG_POLL_INTERVAL: Duration = Duration::from_secs(60);
const POLL_RECONNECT_PAUSE_CEILING: Duration = Duration::from_secs(60);
const PUSHED_ECHO_GRACE: Duration = DEFAULT_BACKOFF_CAP
    .saturating_add(LINK_LOSS_DETECTION)
    .saturating_add(RECONNECT_HANDSHAKE);
const POLLED_ECHO_GRACE: Duration = LONG_POLL_INTERVAL
    .saturating_add(POLL_RECONNECT_PAUSE_CEILING)
    .saturating_add(RECONNECT_HANDSHAKE);
const PENDING_SENDS_PER_PLATFORM: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EchoVerdict {
    Claimed,
    Possible,
    Concurrent,
    Unrelated,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct EchoSpeaker {
    pub(crate) broadcaster: bool,
    pub(crate) connected_bot: bool,
    pub(crate) bot_badge: bool,
}

impl EchoSpeaker {
    fn retires(self, send: &PendingSend) -> bool {
        let streamer_claims = self.broadcaster && send.sender != Some(SenderRole::Bot);
        let bot_claims = self.connected_bot && send.sender != Some(SenderRole::Streamer);
        streamer_claims || bot_claims
    }

    fn vouches_tentatively(self, send: &PendingSend, flags_connected_bot: bool) -> bool {
        !flags_connected_bot && self.bot_badge && send.sender == Some(SenderRole::Bot)
    }

    fn may_have_sent(self, send: &PendingSend) -> bool {
        let as_streamer = self.broadcaster && send.sender != Some(SenderRole::Bot);
        let as_bot =
            (self.connected_bot || self.bot_badge) && send.sender != Some(SenderRole::Streamer);
        as_streamer || as_bot
    }
}

pub(crate) struct ChatLine<'a> {
    pub(crate) message_id: &'a str,
    pub(crate) segments: &'a [ChatSegment],
    pub(crate) speaker: EchoSpeaker,
}

struct PendingSend {
    origin: EventId,
    recorded_at: Instant,
    settled_at: Option<Instant>,
    echoed: bool,
    fingerprint: String,
    sender: Option<SenderRole>,
    message_id: Option<String>,
}

impl PendingSend {
    fn has_message_id(&self, message_id: &str) -> bool {
        !message_id.is_empty() && self.message_id.as_deref() == Some(message_id)
    }

    fn awaits_echo(&self, trusts_echo_ids: bool) -> bool {
        !(trusts_echo_ids && self.message_id.is_some())
    }

    fn echo_still_due(&self, now: Instant, grace: Duration) -> bool {
        !self.echoed
            && self
                .settled_at
                .is_none_or(|settled| now.saturating_duration_since(settled) <= grace)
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
            settled_at: None,
            echoed: false,
            fingerprint,
            sender,
            message_id: None,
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
            send.message_id = message_id.filter(|id| !id.is_empty());
            send.sender = sender.or(send.sender);
            send.settled_at = Some(now);
        }
    }

    pub(crate) fn unconfirmed(&mut self, platform: PlatformId, origin: EventId, now: Instant) {
        if let Some(send) = self.find(platform, origin) {
            send.settled_at = Some(now);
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
        let flags_connected_bot = flags_connected_bot(platform);
        let grace = settled_echo_grace(platform);
        let pending = self.fresh(platform, now);
        if let Some(position) = pending
            .iter()
            .position(|send| send.has_message_id(line.message_id))
        {
            pending.remove(position);
            return EchoVerdict::Claimed;
        }
        let fingerprint = segments_fingerprint(line.segments);
        let echo_shaped = |send: &PendingSend| {
            send.awaits_echo(trusts_echo_ids) && send.fingerprint == fingerprint
        };
        if let Some(position) = pending
            .iter()
            .position(|send| echo_shaped(send) && line.speaker.retires(send))
        {
            pending.remove(position);
            return EchoVerdict::Claimed;
        }
        if let Some(send) = pending
            .iter_mut()
            .filter(|send| {
                echo_shaped(send) && line.speaker.vouches_tentatively(send, flags_connected_bot)
            })
            .min_by_key(|send| send.echoed)
        {
            send.echoed = true;
            return EchoVerdict::Claimed;
        }
        let awaiting = || {
            pending
                .iter()
                .filter(|send| send.awaits_echo(trusts_echo_ids))
        };
        let due = || awaiting().filter(|send| send.echo_still_due(now, grace));
        if awaiting().any(|send| send.fingerprint == fingerprint)
            || due().any(|send| line.speaker.may_have_sent(send))
        {
            EchoVerdict::Possible
        } else if line.speaker.broadcaster && due().next().is_some() {
            EchoVerdict::Concurrent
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

fn flags_connected_bot(platform: PlatformId) -> bool {
    match platform {
        PlatformId::Twitch => true,
        PlatformId::YouTube | PlatformId::Kick => false,
    }
}

fn settled_echo_grace(platform: PlatformId) -> Duration {
    match platform {
        PlatformId::Twitch | PlatformId::Kick => PUSHED_ECHO_GRACE,
        PlatformId::YouTube => POLLED_ECHO_GRACE,
    }
}
