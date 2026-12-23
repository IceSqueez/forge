use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use forge_events::SenderRole;
use forge_net::{CallClass, DEFAULT_BACKOFF_CAP, GatewayTimings};
use forge_types::{ChatSegment, EventId, PlatformId};
use tokio::time::Instant;

use crate::chat::chat_fingerprint::{segments_fingerprint, text_fingerprint};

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

#[derive(Debug, Clone, Copy)]
enum SendStage {
    Queued { since: Instant },
    InFlight { since: Instant },
    Settled { at: Instant },
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum AttemptOrigin {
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
pub(crate) struct OwnChatSends {
    platforms: HashMap<PlatformId, PlatformSends>,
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
        self.fresh(platform, now).admit(PendingSend {
            origin,
            stage: SendStage::Queued { since: now },
            echoed: false,
            fingerprint,
            sender,
            message_id: None,
        });
    }

    pub(crate) fn attempted(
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

    pub(crate) fn delivered(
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

    pub(crate) fn unconfirmed(&mut self, platform: PlatformId, origin: EventId, now: Instant) {
        if let Some(send) = self.fresh(platform, now).resume(origin) {
            send.stage = SendStage::Settled { at: now };
        }
    }

    pub(crate) fn abandon(&mut self, platform: PlatformId, origin: EventId) {
        let Some(sends) = self.platforms.get_mut(&platform) else {
            return;
        };
        sends.live.retain(|send| send.origin != origin);
        sends.parked.retain(|send| send.origin != origin);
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

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWER: EchoSpeaker = EchoSpeaker {
        broadcaster: false,
        connected_bot: false,
        bot_badge: false,
    };
    const BROADCASTER: EchoSpeaker = EchoSpeaker {
        broadcaster: true,
        ..VIEWER
    };
    const CONNECTED_BOT: EchoSpeaker = EchoSpeaker {
        connected_bot: true,
        bot_badge: true,
        ..VIEWER
    };
    const BADGED_BOT: EchoSpeaker = EchoSpeaker {
        bot_badge: true,
        ..VIEWER
    };
    const SENT: &str = "!scene ending";
    const OTHER: &str = "!uptime";
    const PAST_ECHO_WINDOW: u64 = 301;
    const IN_FLIGHT_LIMIT: u64 = 320;

    struct Rig {
        sends: OwnChatSends,
        start: Instant,
        platform: PlatformId,
    }

    impl Rig {
        fn on(platform: PlatformId) -> Self {
            Self {
                sends: OwnChatSends::default(),
                start: Instant::now(),
                platform,
            }
        }

        fn at(&self, secs: u64) -> Instant {
            self.start + Duration::from_secs(secs)
        }

        fn send(&mut self, message: &str, sender: Option<SenderRole>) -> EventId {
            let origin = EventId::new();
            self.sends
                .record(self.platform, origin, message, sender, self.start);
            origin
        }

        fn attempt(
            &mut self,
            request: Option<EventId>,
            message: &str,
            sender: Option<SenderRole>,
            secs: u64,
        ) {
            let origin = match request {
                Some(request) => AttemptOrigin::Routed { request },
                None => AttemptOrigin::Direct {
                    attempt: EventId::new(),
                },
            };
            let now = self.at(secs);
            self.sends
                .attempted(self.platform, origin, message, sender, now);
        }

        fn deliver(&mut self, origin: EventId, message_id: Option<&str>, secs: u64) {
            let now = self.at(secs);
            self.sends.delivered(
                self.platform,
                origin,
                message_id.map(str::to_owned),
                None,
                now,
            );
        }

        fn judge_id(
            &mut self,
            message_id: &str,
            text: &str,
            speaker: EchoSpeaker,
            secs: u64,
        ) -> EchoVerdict {
            let segments = [ChatSegment::Text {
                text: text.to_owned(),
            }];
            let line = ChatLine {
                message_id,
                segments: &segments,
                speaker,
            };
            let now = self.at(secs);
            self.sends.judge(self.platform, &line, now)
        }

        fn judge(&mut self, text: &str, speaker: EchoSpeaker, secs: u64) -> EchoVerdict {
            self.judge_id("echo-id", text, speaker, secs)
        }
    }

    fn grace_of(platform: PlatformId) -> u64 {
        match platform {
            PlatformId::Twitch | PlatformId::Kick => 105,
            PlatformId::YouTube => 145,
        }
    }

    #[test]
    fn an_echo_carrying_the_delivered_message_id_is_claimed_once_whoever_it_seems_to_come_from() {
        for platform in PlatformId::ALL {
            let mut rig = Rig::on(platform);
            let origin = rig.send(SENT, Some(SenderRole::Bot));
            rig.deliver(origin, Some("sent-1"), 0);

            let first = rig.judge_id("sent-1", "rewritten by the platform", VIEWER, 1);
            let second = rig.judge_id("sent-1", "rewritten by the platform", VIEWER, 2);

            assert_eq!(
                (first, second),
                (EchoVerdict::Claimed, EchoVerdict::Unrelated),
                "{platform:?}"
            );
        }
    }

    #[test]
    fn a_send_delivered_with_an_id_closes_to_text_on_twitch_and_youtube_but_not_on_kick() {
        for (platform, verdict) in [
            (PlatformId::Twitch, EchoVerdict::Unrelated),
            (PlatformId::YouTube, EchoVerdict::Unrelated),
            (PlatformId::Kick, EchoVerdict::Claimed),
        ] {
            let mut rig = Rig::on(platform);
            let origin = rig.send(SENT, None);
            rig.deliver(origin, Some("sent-1"), 0);

            assert_eq!(rig.judge(SENT, BROADCASTER, 1), verdict, "{platform:?}");
        }
    }

    #[test]
    fn a_same_text_line_claims_only_when_its_speaker_could_have_sent_the_role_on_record() {
        for (sender, speaker, verdict) in [
            (None, BROADCASTER, EchoVerdict::Claimed),
            (
                Some(SenderRole::Streamer),
                BROADCASTER,
                EchoVerdict::Claimed,
            ),
            (Some(SenderRole::Bot), BROADCASTER, EchoVerdict::Possible),
            (None, CONNECTED_BOT, EchoVerdict::Claimed),
            (Some(SenderRole::Bot), CONNECTED_BOT, EchoVerdict::Claimed),
            (
                Some(SenderRole::Streamer),
                CONNECTED_BOT,
                EchoVerdict::Possible,
            ),
            (Some(SenderRole::Bot), BADGED_BOT, EchoVerdict::Possible),
            (None, VIEWER, EchoVerdict::Possible),
        ] {
            let mut rig = Rig::on(PlatformId::Twitch);
            rig.send(SENT, sender);

            assert_eq!(
                rig.judge(SENT, speaker, 1),
                verdict,
                "{sender:?} {speaker:?}"
            );
        }
    }

    #[test]
    fn where_the_connected_bot_is_not_flagged_a_bot_badge_claims_only_a_bot_send() {
        for platform in [PlatformId::Kick, PlatformId::YouTube] {
            for (sender, verdict) in [
                (Some(SenderRole::Bot), EchoVerdict::Claimed),
                (Some(SenderRole::Streamer), EchoVerdict::Possible),
                (None, EchoVerdict::Possible),
            ] {
                let mut rig = Rig::on(platform);
                rig.send(SENT, sender);

                assert_eq!(
                    rig.judge(SENT, BADGED_BOT, 1),
                    verdict,
                    "{platform:?} {sender:?}"
                );
            }
        }
    }

    #[test]
    fn a_badge_only_echo_keeps_the_bot_send_for_later_copies_but_ends_its_role_demotion() {
        let mut rig = Rig::on(PlatformId::Kick);
        rig.send(SENT, Some(SenderRole::Bot));
        let before = rig.judge(OTHER, BROADCASTER, 1);

        let verdicts = (
            rig.judge(SENT, BADGED_BOT, 2),
            rig.judge(SENT, BADGED_BOT, 3),
            rig.judge(OTHER, BROADCASTER, 4),
            rig.judge(SENT, VIEWER, 5),
        );

        assert_eq!(
            (before, verdicts),
            (
                EchoVerdict::Concurrent,
                (
                    EchoVerdict::Claimed,
                    EchoVerdict::Claimed,
                    EchoVerdict::Unrelated,
                    EchoVerdict::Possible
                )
            )
        );
    }

    #[test]
    fn a_line_that_cannot_claim_leaves_the_send_open_for_its_real_echo() {
        let mut rig = Rig::on(PlatformId::Kick);
        rig.send(SENT, Some(SenderRole::Streamer));

        let viewer = rig.judge(SENT, VIEWER, 1);
        let echo = rig.judge(SENT, BROADCASTER, 2);
        let after = rig.judge(SENT, BROADCASTER, 3);

        assert_eq!(
            (viewer, echo, after),
            (
                EchoVerdict::Possible,
                EchoVerdict::Claimed,
                EchoVerdict::Unrelated
            )
        );
    }

    #[test]
    fn a_settled_send_demotes_by_role_only_until_its_platform_grace_runs_out() {
        for platform in PlatformId::ALL {
            let grace = grace_of(platform);
            for (sender, within) in [
                (None, EchoVerdict::Possible),
                (Some(SenderRole::Bot), EchoVerdict::Concurrent),
            ] {
                let mut rig = Rig::on(platform);
                let origin = rig.send(SENT, sender);
                rig.deliver(origin, None, 10);

                let verdicts = (
                    rig.judge(OTHER, BROADCASTER, 10 + grace),
                    rig.judge(OTHER, BROADCASTER, 10 + grace + 1),
                );

                assert_eq!(
                    verdicts,
                    (within, EchoVerdict::Unrelated),
                    "{platform:?} {sender:?}"
                );
            }
        }
    }

    #[test]
    fn a_queued_send_stays_due_for_the_whole_echo_window() {
        let mut rig = Rig::on(PlatformId::Twitch);
        rig.send(SENT, None);

        let verdicts = (
            rig.judge(OTHER, BROADCASTER, 300),
            rig.judge(OTHER, BROADCASTER, 301),
        );

        assert_eq!(verdicts, (EchoVerdict::Possible, EchoVerdict::Unrelated));
    }

    #[test]
    fn an_unconfirmed_send_starts_the_grace_but_stays_claimable_by_its_text() {
        let mut rig = Rig::on(PlatformId::Twitch);
        let origin = rig.send(SENT, None);
        let settled = rig.at(5);
        rig.sends.unconfirmed(PlatformId::Twitch, origin, settled);

        let verdicts = (
            rig.judge(OTHER, BROADCASTER, 5 + grace_of(PlatformId::Twitch) + 1),
            rig.judge(SENT, BROADCASTER, 299),
        );

        assert_eq!(verdicts, (EchoVerdict::Unrelated, EchoVerdict::Claimed));
    }

    #[test]
    fn a_matching_text_marks_a_line_possible_for_the_whole_echo_window() {
        let mut rig = Rig::on(PlatformId::Kick);
        let origin = rig.send(SENT, Some(SenderRole::Bot));
        rig.deliver(origin, None, 0);

        let verdicts = (rig.judge(SENT, VIEWER, 300), rig.judge(SENT, VIEWER, 301));

        assert_eq!(verdicts, (EchoVerdict::Possible, EchoVerdict::Unrelated));
    }

    #[test]
    fn a_send_the_platform_never_delivered_is_forgotten() {
        let mut rig = Rig::on(PlatformId::Kick);
        let origin = rig.send(SENT, None);

        rig.sends.abandon(PlatformId::Kick, origin);

        assert_eq!(rig.judge(SENT, BROADCASTER, 1), EchoVerdict::Unrelated);
    }

    #[test]
    fn the_oldest_send_makes_room_once_a_platform_holds_its_limit() {
        for (sends, oldest_kept) in [(256, true), (257, false)] {
            let mut rig = Rig::on(PlatformId::Kick);
            for index in 0..sends {
                rig.send(&format!("line {index}"), None);
            }

            let oldest = rig.judge("line 0", VIEWER, 1);

            assert_eq!(
                oldest == EchoVerdict::Possible,
                oldest_kept,
                "{sends} sends"
            );
        }
    }

    #[test]
    fn a_blank_send_and_a_send_on_another_platform_leave_nothing_open() {
        let mut rig = Rig::on(PlatformId::Twitch);
        rig.send(" \t ", None);
        rig.sends
            .record(PlatformId::Kick, EventId::new(), SENT, None, rig.start);

        assert_eq!(rig.judge(SENT, BROADCASTER, 1), EchoVerdict::Unrelated);
    }

    #[test]
    fn an_attempt_promotes_its_queued_request_instead_of_opening_a_second_send() {
        for attempted_at in [0, PAST_ECHO_WINDOW + 1] {
            let mut rig = Rig::on(PlatformId::Kick);
            let request = rig.send(SENT, None);
            rig.attempt(Some(request), SENT, None, attempted_at);
            rig.deliver(request, None, attempted_at + 10);

            let after_window = rig.judge(SENT, VIEWER, attempted_at + 10 + PAST_ECHO_WINDOW);

            assert_eq!(after_window, EchoVerdict::Unrelated, "{attempted_at} s");
        }
    }

    #[test]
    fn a_promoted_request_takes_the_role_its_attempt_reports() {
        let mut rig = Rig::on(PlatformId::Twitch);
        let request = rig.send(SENT, None);
        rig.attempt(Some(request), SENT, Some(SenderRole::Bot), 1);

        assert_eq!(rig.judge(SENT, BROADCASTER, 2), EchoVerdict::Possible);
    }

    #[test]
    fn an_in_flight_send_stays_due_until_the_send_request_ceiling_passes_the_echo_window() {
        for (wait, verdict) in [
            (IN_FLIGHT_LIMIT, EchoVerdict::Claimed),
            (IN_FLIGHT_LIMIT + 1, EchoVerdict::Unrelated),
        ] {
            let mut rig = Rig::on(PlatformId::Kick);
            let request = rig.send(SENT, None);
            rig.attempt(Some(request), SENT, None, 10);

            assert_eq!(rig.judge(SENT, BROADCASTER, 10 + wait), verdict, "{wait} s");
        }
    }

    #[test]
    fn an_in_flight_send_past_its_ceiling_returns_when_its_outcome_arrives() {
        let mut rig = Rig::on(PlatformId::Kick);
        let request = rig.send(SENT, None);
        rig.attempt(Some(request), SENT, None, 0);
        rig.judge(OTHER, BROADCASTER, IN_FLIGHT_LIMIT + 1);

        rig.deliver(request, None, IN_FLIGHT_LIMIT + 2);

        assert_eq!(
            rig.judge(SENT, BROADCASTER, IN_FLIGHT_LIMIT + 3),
            EchoVerdict::Claimed
        );
    }

    #[test]
    fn a_direct_attempt_is_settled_by_its_own_outcome_and_leaves_a_queued_request_alone() {
        let mut rig = Rig::on(PlatformId::Kick);
        rig.send(SENT, None);
        let direct = EventId::new();
        let now = rig.at(0);
        rig.sends.attempted(
            PlatformId::Kick,
            AttemptOrigin::Direct { attempt: direct },
            SENT,
            None,
            now,
        );
        rig.deliver(direct, None, 10);

        assert_eq!(
            rig.judge(SENT, VIEWER, 10 + PAST_ECHO_WINDOW),
            EchoVerdict::Unrelated
        );
    }

    #[test]
    fn an_attempt_with_other_text_than_its_request_opens_its_own_send() {
        let mut rig = Rig::on(PlatformId::Kick);
        let request = rig.send(SENT, None);
        rig.attempt(Some(request), OTHER, None, 0);

        let verdicts = (
            rig.judge(OTHER, BROADCASTER, 1),
            rig.judge(SENT, BROADCASTER, 2),
        );

        assert_eq!(verdicts, (EchoVerdict::Claimed, EchoVerdict::Claimed));
    }

    #[test]
    fn an_attempt_for_a_request_never_seen_is_settled_by_the_outcome_of_that_request() {
        let mut rig = Rig::on(PlatformId::Kick);
        let request = EventId::new();
        rig.attempt(Some(request), SENT, None, 0);
        rig.deliver(request, None, 10);

        assert_eq!(
            rig.judge(SENT, VIEWER, 10 + PAST_ECHO_WINDOW),
            EchoVerdict::Unrelated
        );
    }

    #[test]
    fn an_attempt_for_a_request_never_seen_is_closed_when_that_request_is_not_delivered() {
        let mut rig = Rig::on(PlatformId::Kick);
        let request = EventId::new();
        rig.attempt(Some(request), SENT, None, 0);

        rig.sends.abandon(PlatformId::Kick, request);

        assert_eq!(rig.judge(SENT, BROADCASTER, 1), EchoVerdict::Unrelated);
    }

    #[test]
    fn a_request_queued_past_the_echo_window_is_claimed_once_its_outcome_arrives() {
        for unconfirmed in [false, true] {
            let mut rig = Rig::on(PlatformId::Kick);
            let request = rig.send(SENT, None);
            let parked = rig.judge(SENT, BROADCASTER, PAST_ECHO_WINDOW);
            let outcome_at = PAST_ECHO_WINDOW + 100;
            if unconfirmed {
                let now = rig.at(outcome_at);
                rig.sends.unconfirmed(PlatformId::Kick, request, now);
            } else {
                rig.deliver(request, None, outcome_at);
            }

            let echo = rig.judge(SENT, BROADCASTER, outcome_at + 1);

            assert_eq!(
                (parked, echo),
                (EchoVerdict::Unrelated, EchoVerdict::Claimed),
                "unconfirmed {unconfirmed}"
            );
        }
    }

    #[test]
    fn a_request_attempted_after_its_echo_window_is_closed_when_not_delivered() {
        let mut rig = Rig::on(PlatformId::Kick);
        let request = rig.send(SENT, None);
        rig.attempt(Some(request), SENT, None, PAST_ECHO_WINDOW + 1);

        rig.sends.abandon(PlatformId::Kick, request);

        assert_eq!(
            rig.judge(SENT, BROADCASTER, PAST_ECHO_WINDOW + 2),
            EchoVerdict::Unrelated
        );
    }

    #[test]
    fn a_parked_request_the_platform_never_delivered_cannot_return() {
        let mut rig = Rig::on(PlatformId::Kick);
        let request = rig.send(SENT, None);
        rig.judge(SENT, BROADCASTER, PAST_ECHO_WINDOW);

        rig.sends.abandon(PlatformId::Kick, request);
        rig.deliver(request, None, PAST_ECHO_WINDOW + 1);

        assert_eq!(
            rig.judge(SENT, BROADCASTER, PAST_ECHO_WINDOW + 2),
            EchoVerdict::Unrelated
        );
    }

    #[test]
    fn a_full_platform_drops_its_oldest_settled_send_before_any_unsettled_one() {
        let mut rig = Rig::on(PlatformId::Kick);
        let origins: Vec<EventId> = (0..256)
            .map(|index| rig.send(&format!("line {index}"), None))
            .collect();
        rig.deliver(origins[5], None, 0);
        rig.deliver(origins[9], None, 0);

        rig.send("line 256", None);

        assert_eq!(
            (
                rig.judge("line 0", VIEWER, 1),
                rig.judge("line 5", VIEWER, 1),
                rig.judge("line 9", VIEWER, 1),
            ),
            (
                EchoVerdict::Possible,
                EchoVerdict::Unrelated,
                EchoVerdict::Possible
            )
        );
    }

    #[test]
    fn an_unsettled_send_pushed_out_of_a_full_platform_returns_on_its_outcome() {
        let mut rig = Rig::on(PlatformId::Kick);
        let oldest = rig.send("line 0", None);
        for index in 1..=256 {
            rig.send(&format!("line {index}"), None);
        }

        rig.deliver(oldest, None, 1);

        assert_eq!(rig.judge("line 0", BROADCASTER, 2), EchoVerdict::Claimed);
    }

    #[test]
    fn parked_sends_past_the_platform_limit_forget_the_oldest() {
        let mut rig = Rig::on(PlatformId::Kick);
        let origins: Vec<EventId> = (0..513)
            .map(|index| rig.send(&format!("line {index}"), None))
            .collect();

        let returned = [0, 1].map(|index| {
            rig.deliver(origins[index], None, 1);
            rig.judge(&format!("line {index}"), VIEWER, 2)
        });

        assert_eq!(returned, [EchoVerdict::Unrelated, EchoVerdict::Possible]);
    }
}
