use std::collections::VecDeque;
use std::time::Instant;

use forge_events::{ChatReceiveHealth, SendOrigin};
use forge_platform_core::ChatEchoBounds;
use forge_types::{AuthorAccount, EventId};

use super::blanket_guard::{BlanketGuard, outcome_deadline};
use super::facts::{DispatchFact, LineVerdict, ObservedLine, OutcomeFact};
use super::healthy_receive_clock::HealthyReceiveClock;
use super::open_send::{Coverage, OpenSend, SendStage};

pub(super) const OPEN_SENDS_PER_PLATFORM: usize = 256;
const OPERATOR_SENDS_PER_PLATFORM: usize = 256;
const EARLY_ECHO_IDS_PER_PLATFORM: usize = 256;

struct EarlyEchoId {
    message_id: String,
    seen_at: Instant,
}

pub(super) struct PlatformEchoes {
    bounds: ChatEchoBounds,
    clock: HealthyReceiveClock,
    sends: VecDeque<OpenSend>,
    operator_sends: VecDeque<EventId>,
    early_echo_ids: VecDeque<EarlyEchoId>,
    blanket: BlanketGuard,
}

impl PlatformEchoes {
    pub(super) fn cold(bounds: ChatEchoBounds) -> Self {
        Self {
            bounds,
            clock: HealthyReceiveClock::default(),
            sends: VecDeque::new(),
            operator_sends: VecDeque::new(),
            early_echo_ids: VecDeque::new(),
            blanket: BlanketGuard::cold_start(),
        }
    }

    pub(super) fn dispatched(&mut self, dispatch: DispatchFact, at: Instant) {
        let at = self.advance(at);
        match dispatch.origin {
            SendOrigin::Operator => {
                if self.operator_sends.len() >= OPERATOR_SENDS_PER_PLATFORM {
                    self.operator_sends.pop_front();
                }
                self.operator_sends.push_back(dispatch.send);
            }
            SendOrigin::Automation => {
                if self.sends.iter().any(|send| send.key == dispatch.send) {
                    return;
                }
                self.admit(OpenSend {
                    key: dispatch.send,
                    coverage: Coverage::acting_as(dispatch.acting, self.bounds.bot_send_echo),
                    text: dispatch.text,
                    message_id: None,
                    stage: SendStage::Dispatched { at },
                });
            }
        }
    }

    pub(super) fn settled(&mut self, send: EventId, outcome: OutcomeFact, at: Instant) {
        let at = self.advance(at);
        if let Some(position) = self.operator_sends.iter().position(|key| *key == send) {
            self.operator_sends.remove(position);
            return;
        }
        let settled_at_healthy = self.clock.healthy_time_at(at);
        let known = self.sends.iter().position(|open| open.key == send);
        match outcome {
            OutcomeFact::NotDelivered => {
                if let Some(position) = known {
                    self.sends.remove(position);
                }
            }
            OutcomeFact::Unknown => match known.and_then(|position| self.sends.get_mut(position)) {
                Some(open) => open.settle(settled_at_healthy),
                None => self.admit(OpenSend {
                    key: send,
                    coverage: Coverage::EVERY_OWN_ACCOUNT,
                    text: String::new(),
                    message_id: None,
                    stage: SendStage::AwaitingEcho { settled_at_healthy },
                }),
            },
            OutcomeFact::Delivered {
                message_id,
                acting,
                text,
            } => {
                let message_id = message_id.filter(|id| !id.is_empty());
                if message_id
                    .as_deref()
                    .is_some_and(|id| self.take_early_echo_id(id))
                {
                    if let Some(position) = known {
                        self.sends.remove(position);
                    }
                    return;
                }
                let bot_send_echo = self.bounds.bot_send_echo;
                match known.and_then(|position| self.sends.get_mut(position)) {
                    Some(open) => {
                        if acting.is_some() {
                            open.coverage = Coverage::acting_as(acting, bot_send_echo);
                        }
                        open.message_id = message_id;
                        open.settle(settled_at_healthy);
                    }
                    None => self.admit(OpenSend {
                        key: send,
                        coverage: Coverage::acting_as(acting, bot_send_echo),
                        text,
                        message_id,
                        stage: SendStage::AwaitingEcho { settled_at_healthy },
                    }),
                }
            }
        }
    }

    pub(super) fn receive_health(&mut self, health: ChatReceiveHealth, at: Instant) {
        let at = self.advance(at);
        self.clock.set_health(health, at);
    }

    pub(super) fn judge(&mut self, line: &ObservedLine<'_>, at: Instant) -> LineVerdict {
        let at = self.advance(at);
        if !line.mirrored
            && let Some(position) = self
                .sends
                .iter()
                .position(|send| send.carries_message_id(line.message_id))
        {
            self.sends.remove(position);
            return LineVerdict::ForgeLine;
        }
        if line.account == AuthorAccount::Other {
            return LineVerdict::Genuine;
        }
        self.remember_early_echo_id(line, at);
        if line.account == AuthorAccount::ConnectedBot {
            return LineVerdict::ForgeLine;
        }
        let mut covering = self
            .sends
            .iter()
            .filter(|send| send.coverage.covers(line.account))
            .peekable();
        let covered = covering.peek().is_some();
        if covering.any(|send| send.carries_text(line.text)) {
            LineVerdict::ForgeLine
        } else if covered || self.blanket.is_active() {
            LineVerdict::UnverifiedOwnLine
        } else {
            LineVerdict::Genuine
        }
    }

    fn advance(&mut self, at: Instant) -> Instant {
        let at = self.clock.reach(at);
        let ceiling = self.bounds.send_call_ceiling;
        let echo_bound = self.bounds.echo_bound;
        for send in &mut self.sends {
            if let SendStage::Dispatched { at: dispatched_at } = send.stage {
                let deadline = outcome_deadline(dispatched_at, ceiling);
                if deadline <= at {
                    send.stage = SendStage::AwaitingEcho {
                        settled_at_healthy: self.clock.healthy_time_at(deadline),
                    };
                }
            }
        }
        let healthy_now = self.clock.healthy_time_at(at);
        self.sends.retain(|send| match send.stage {
            SendStage::Dispatched { .. } => true,
            SendStage::AwaitingEcho { settled_at_healthy } => {
                healthy_now.saturating_sub(settled_at_healthy) <= echo_bound
            }
        });
        self.blanket.advance(at, &self.clock, echo_bound);
        while self
            .early_echo_ids
            .front()
            .is_some_and(|early| at.saturating_duration_since(early.seen_at) > ceiling)
        {
            self.early_echo_ids.pop_front();
        }
        at
    }

    fn admit(&mut self, send: OpenSend) {
        if self.sends.len() >= OPEN_SENDS_PER_PLATFORM
            && let Some(oldest) = self.sends.pop_front()
        {
            self.blanket
                .absorb(oldest.stage, self.bounds.send_call_ceiling);
        }
        self.sends.push_back(send);
    }

    fn remember_early_echo_id(&mut self, line: &ObservedLine<'_>, at: Instant) {
        let awaited = !line.mirrored
            && !line.message_id.is_empty()
            && self
                .sends
                .iter()
                .any(|send| send.is_dispatched() && send.coverage.covers(line.account));
        if !awaited {
            return;
        }
        if self.early_echo_ids.len() >= EARLY_ECHO_IDS_PER_PLATFORM {
            self.early_echo_ids.pop_front();
        }
        self.early_echo_ids.push_back(EarlyEchoId {
            message_id: line.message_id.to_owned(),
            seen_at: at,
        });
    }

    fn take_early_echo_id(&mut self, message_id: &str) -> bool {
        let Some(position) = self
            .early_echo_ids
            .iter()
            .position(|early| early.message_id == message_id)
        else {
            return false;
        };
        self.early_echo_ids.remove(position);
        true
    }
}
