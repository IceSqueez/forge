use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use forge_events::SenderRole;
use forge_net::{CallClass, DEFAULT_BACKOFF_CAP, GatewayTimings};
use forge_types::{ChatSegment, EventId, PlatformId};

use crate::chat_fingerprint::{segments_fingerprint, text_fingerprint};

const ECHO_WINDOW: Duration = Duration::from_secs(300);
const CHAT_SEND_REQUEST_CEILING: Duration = GatewayTimings::DEFAULT
    .max_throttle_wait
    .saturating_add(CallClass::Interactive.total_budget());
const IN_FLIGHT_CEILING: Duration = CHAT_SEND_REQUEST_CEILING.saturating_add(ECHO_WINDOW);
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
pub enum EchoVerdict {
    Claimed,
    Possible,
    Concurrent,
    Unrelated,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EchoSpeaker {
    pub broadcaster: bool,
    pub connected_bot: bool,
    pub bot_badge: bool,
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

pub struct ChatLine<'a> {
    pub message_id: &'a str,
    pub segments: &'a [ChatSegment],
    pub speaker: EchoSpeaker,
}

#[derive(Debug, Clone, Copy)]
enum SendStage {
    Queued { since: Instant },
    InFlight { since: Instant },
    Settled { at: Instant },
}

#[derive(Debug, Clone, Copy)]
pub enum AttemptOrigin {
    Routed { request: EventId },
    Direct { attempt: EventId },
}

impl AttemptOrigin {
    fn outcome_origin(self) -> EventId {
        match self {
            Self::Routed { request } => request,
            Self::Direct { attempt } => attempt,
        }
    }
}

struct PendingSend {
    origin: EventId,
    stage: SendStage,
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

    fn is_settled(&self) -> bool {
        matches!(self.stage, SendStage::Settled { .. })
    }

    fn outlived_echo_window(&self, now: Instant) -> bool {
        let (opened, lifetime) = match self.stage {
            SendStage::Queued { since } => (since, ECHO_WINDOW),
            SendStage::InFlight { since } => (since, IN_FLIGHT_CEILING),
            SendStage::Settled { at } => (at, ECHO_WINDOW),
        };
        now.saturating_duration_since(opened) > lifetime
    }

    fn echo_still_due(&self, now: Instant, grace: Duration) -> bool {
        !self.echoed
            && match self.stage {
                SendStage::Settled { at } => now.saturating_duration_since(at) <= grace,
                SendStage::Queued { .. } | SendStage::InFlight { .. } => true,
            }
    }
}

#[derive(Default)]
struct PlatformSends {
    live: VecDeque<PendingSend>,
    parked: VecDeque<PendingSend>,
}

impl PlatformSends {
    fn prune(&mut self, now: Instant) {
        let (outlived, live) = std::mem::take(&mut self.live)
            .into_iter()
            .partition::<VecDeque<_>, _>(|send| send.outlived_echo_window(now));
        self.live = live;
        for send in outlived.into_iter().filter(|send| !send.is_settled()) {
            self.park(send);
        }
    }

    fn admit(&mut self, send: PendingSend) -> &mut PendingSend {
        if self.live.len() >= PENDING_SENDS_PER_PLATFORM {
            let evicted = match self.live.iter().position(PendingSend::is_settled) {
                Some(position) => self.live.remove(position),
                None => self.live.pop_front(),
            };
            if let Some(unsettled) = evicted.filter(|send| !send.is_settled()) {
                self.park(unsettled);
            }
        }
        self.live.push_back(send);
        let newest = self.live.len() - 1;
        &mut self.live[newest]
    }

    fn park(&mut self, send: PendingSend) {
        if self.parked.len() >= PENDING_SENDS_PER_PLATFORM {
            self.parked.pop_front();
        }
        self.parked.push_back(send);
    }

    fn resume(&mut self, origin: EventId) -> Option<&mut PendingSend> {
        if let Some(position) = self.live.iter().position(|send| send.origin == origin) {
            return self.live.get_mut(position);
        }
        let position = self.parked.iter().position(|send| send.origin == origin)?;
        let send = self.parked.remove(position)?;
        Some(self.admit(send))
    }
}

#[derive(Default)]
pub struct OwnChatSends {
    platforms: HashMap<PlatformId, PlatformSends>,
}

impl OwnChatSends {
    pub fn record(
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
        self.fresh(platform, now).admit(PendingSend {
            origin,
            stage: SendStage::Queued { since: now },
            echoed: false,
            fingerprint,
            sender,
            message_id: None,
        });
    }

    pub fn attempted(
        &mut self,
        platform: PlatformId,
        origin: AttemptOrigin,
        message: &str,
        sender: Option<SenderRole>,
        now: Instant,
    ) {
        let fingerprint = text_fingerprint(message);
        if fingerprint.is_empty() {
            return;
        }
        let sends = self.fresh(platform, now);
        let queued = match origin {
            AttemptOrigin::Routed { request } => sends.resume(request).filter(|send| {
                matches!(send.stage, SendStage::Queued { .. }) && send.fingerprint == fingerprint
            }),
            AttemptOrigin::Direct { .. } => None,
        };
        if let Some(queued) = queued {
            queued.stage = SendStage::InFlight { since: now };
            queued.sender = sender.or(queued.sender);
            return;
        }
        sends.admit(PendingSend {
            origin: origin.outcome_origin(),
            stage: SendStage::InFlight { since: now },
            echoed: false,
            fingerprint,
            sender,
            message_id: None,
        });
    }

    pub fn delivered(
        &mut self,
        platform: PlatformId,
        origin: EventId,
        message_id: Option<String>,
        sender: Option<SenderRole>,
        now: Instant,
    ) {
        if let Some(send) = self.fresh(platform, now).resume(origin) {
            send.message_id = message_id.filter(|id| !id.is_empty());
            send.sender = sender.or(send.sender);
            send.stage = SendStage::Settled { at: now };
        }
    }

    pub fn unconfirmed(&mut self, platform: PlatformId, origin: EventId, now: Instant) {
        if let Some(send) = self.fresh(platform, now).resume(origin) {
            send.stage = SendStage::Settled { at: now };
        }
    }

    pub fn abandon(&mut self, platform: PlatformId, origin: EventId) {
        let Some(sends) = self.platforms.get_mut(&platform) else {
            return;
        };
        sends.live.retain(|send| send.origin != origin);
        sends.parked.retain(|send| send.origin != origin);
    }

    pub fn judge(
        &mut self,
        platform: PlatformId,
        line: &ChatLine<'_>,
        now: Instant,
    ) -> EchoVerdict {
        let trusts_echo_ids = echo_reuses_sent_message_id(platform);
        let flags_connected_bot = flags_connected_bot(platform);
        let grace = settled_echo_grace(platform);
        let pending = &mut self.fresh(platform, now).live;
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

    fn fresh(&mut self, platform: PlatformId, now: Instant) -> &mut PlatformSends {
        let sends = self.platforms.entry(platform).or_default();
        sends.prune(now);
        sends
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
