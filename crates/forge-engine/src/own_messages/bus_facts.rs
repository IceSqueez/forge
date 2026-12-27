use std::time::Instant;

use forge_audience_state::{segments_fingerprint, text_fingerprint};
use forge_events::{
    ChatReceiveHealthChanged, ChatSendFailed, ChatSent, CorrelatedChatSendAttempt, Event,
    FailedDelivery, TypedEvent,
};
use forge_types::{ChatPayload, EventId, PlatformId};
use serde::Deserialize;

use super::facts::{DispatchFact, LineVerdict, ObservedLine, OutcomeFact};
use super::model::{EchoBoundsOf, OwnMessageModel};

pub(crate) struct OwnMessages {
    model: OwnMessageModel,
    last_verdict: Option<(EventId, LineVerdict)>,
}

impl OwnMessages {
    pub(crate) fn new(bounds_of: EchoBoundsOf) -> Self {
        Self {
            model: OwnMessageModel::new(bounds_of),
            last_verdict: None,
        }
    }

    pub(crate) fn observe(&mut self, event: &Event, at: Instant) {
        let Some(platform) = event.source.to_platform_id() else {
            return;
        };
        if let Some(correlated) = CorrelatedChatSendAttempt::from_event(event) {
            let attempt = correlated.attempt;
            let dispatch = DispatchFact {
                send: correlated.outcomes_caused_by.unwrap_or(event.id),
                origin: attempt.origin,
                acting: attempt.sent_as,
                text: text_fingerprint(&attempt.message),
            };
            self.model.dispatched(platform, dispatch, at);
        } else if let Some(sent) = ChatSent::from_event(event) {
            let outcome = OutcomeFact::Delivered {
                message_id: sent.message_id,
                acting: sent.sent_as.map(|acting| acting.role),
                text: text_fingerprint(&sent.message),
            };
            self.settle(platform, event, outcome, at);
        } else if let Some(failed) = ChatSendFailed::from_event(event) {
            let outcome = match failed.delivery {
                FailedDelivery::NotDelivered => OutcomeFact::NotDelivered,
                FailedDelivery::Unconfirmed => OutcomeFact::Unknown,
            };
            self.settle(platform, event, outcome, at);
        } else if let Some(changed) = ChatReceiveHealthChanged::from_event(event) {
            self.model.receive_health(platform, changed.health, at);
        } else {
            self.verdict_of(event, at);
        }
    }

    pub(crate) fn verdict_of(&mut self, event: &Event, at: Instant) -> LineVerdict {
        if let Some((judged, verdict)) = self.last_verdict
            && judged == event.id
        {
            return verdict;
        }
        let verdict = self.judge(event, at);
        self.last_verdict = Some((event.id, verdict));
        verdict
    }

    fn settle(&mut self, platform: PlatformId, event: &Event, outcome: OutcomeFact, at: Instant) {
        if let Some(send) = event.caused_by {
            self.model.settled(platform, send, outcome, at);
        }
    }

    fn judge(&mut self, event: &Event, at: Instant) -> LineVerdict {
        if event.is_rehearsal() {
            return LineVerdict::Genuine;
        }
        let (Some(platform), Some(chat)) = (event.source.to_platform_id(), chat_line(event)) else {
            return LineVerdict::Genuine;
        };
        let text = segments_fingerprint(&chat.segments);
        let line = ObservedLine {
            message_id: &chat.platform_msg_id,
            account: chat.author_account,
            mirrored: chat.mirrored,
            text: &text,
        };
        self.model.judge(platform, &line, at)
    }
}

fn chat_line(event: &Event) -> Option<ChatPayload> {
    event
        .payload
        .get(ChatPayload::KEY)
        .and_then(|value| ChatPayload::deserialize(value).ok())
        .filter(|chat| !chat.is_event)
}
