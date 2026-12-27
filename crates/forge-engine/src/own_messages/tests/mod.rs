use std::time::{Duration, Instant};

use forge_events::{ChatReceiveHealth, SendOrigin, SenderRole};
use forge_platform_core::{BotSendEcho, ChatEchoBounds};
use forge_types::{AuthorAccount, EventId, PlatformId};

use super::facts::{DispatchFact, LineVerdict, ObservedLine, OutcomeFact};
use super::model::{EchoBoundsOf, OwnMessageModel};

mod bus_adapter;
mod expiry;
mod generated_sequences;
mod verdicts;

const ECHO_BOUND: Duration = Duration::from_secs(10);
const SEND_CALL_CEILING: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_millis(1);
const WARM: Duration = ECHO_BOUND.saturating_add(TICK);
const PLATFORM: PlatformId = PlatformId::Twitch;
const LINE: &str = "thanks for the follow";

fn bot_account_echo(_: PlatformId) -> ChatEchoBounds {
    ChatEchoBounds {
        echo_bound: ECHO_BOUND,
        send_call_ceiling: SEND_CALL_CEILING,
        bot_send_echo: BotSendEcho::BotAccount,
    }
}

fn bot_or_streamer_echo(platform: PlatformId) -> ChatEchoBounds {
    bot_account_echo(platform).echoing_bot_sends_as(BotSendEcho::BotOrStreamerAccount)
}

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

struct Rig {
    model: OwnMessageModel,
    base: Instant,
}

impl Rig {
    fn cold() -> Self {
        Self::cold_with(bot_account_echo)
    }

    fn cold_with(bounds_of: EchoBoundsOf) -> Self {
        Self {
            model: OwnMessageModel::new(bounds_of),
            base: Instant::now(),
        }
    }

    fn warm() -> Self {
        Self::warm_with(bot_account_echo)
    }

    fn warm_with(bounds_of: EchoBoundsOf) -> Self {
        let mut rig = Self::cold_with(bounds_of);
        rig.health(Duration::ZERO, ChatReceiveHealth::Healthy);
        rig
    }

    fn at(&self, offset: Duration) -> Instant {
        self.base + offset
    }

    fn health(&mut self, t: Duration, health: ChatReceiveHealth) {
        self.health_on(PLATFORM, t, health);
    }

    fn health_on(&mut self, platform: PlatformId, t: Duration, health: ChatReceiveHealth) {
        let at = self.at(t);
        self.model.receive_health(platform, health, at);
    }

    fn dispatch(
        &mut self,
        t: Duration,
        origin: SendOrigin,
        acting: Option<SenderRole>,
        text: &str,
    ) -> EventId {
        self.dispatch_on(PLATFORM, t, origin, acting, text)
    }

    fn dispatch_on(
        &mut self,
        platform: PlatformId,
        t: Duration,
        origin: SendOrigin,
        acting: Option<SenderRole>,
        text: &str,
    ) -> EventId {
        let send = EventId::new();
        let at = self.at(t);
        self.model.dispatched(
            platform,
            DispatchFact {
                send,
                origin,
                acting,
                text: text.to_owned(),
            },
            at,
        );
        send
    }

    fn automation(&mut self, t: Duration, acting: Option<SenderRole>, text: &str) -> EventId {
        self.dispatch(t, SendOrigin::Automation, acting, text)
    }

    fn settle(&mut self, t: Duration, send: EventId, outcome: OutcomeFact) {
        self.settle_on(PLATFORM, t, send, outcome);
    }

    fn settle_on(
        &mut self,
        platform: PlatformId,
        t: Duration,
        send: EventId,
        outcome: OutcomeFact,
    ) {
        let at = self.at(t);
        self.model.settled(platform, send, outcome, at);
    }

    fn delivered(&mut self, t: Duration, send: EventId, message_id: Option<&str>, text: &str) {
        self.settle(
            t,
            send,
            OutcomeFact::Delivered {
                message_id: message_id.map(str::to_owned),
                acting: None,
                text: text.to_owned(),
            },
        );
    }

    fn line(
        &mut self,
        t: Duration,
        account: AuthorAccount,
        message_id: &str,
        text: &str,
    ) -> LineVerdict {
        self.observe(PLATFORM, t, account, message_id, false, text)
    }

    fn observe(
        &mut self,
        platform: PlatformId,
        t: Duration,
        account: AuthorAccount,
        message_id: &str,
        mirrored: bool,
        text: &str,
    ) -> LineVerdict {
        let at = self.at(t);
        self.model.judge(
            platform,
            &ObservedLine {
                message_id,
                account,
                mirrored,
                text,
            },
            at,
        )
    }

    fn streamer_line(&mut self, t: Duration, text: &str) -> LineVerdict {
        self.line(
            t,
            AuthorAccount::Streamer,
            &EventId::new().to_string(),
            text,
        )
    }
}
