use forge_events::{
    ChatSendAttempt, ChatSendFailed, ChatSendRequest, ChatSent, CorrelatedChatSendAttempt, Event,
    EventSource, FailedDelivery, TypedEvent,
};
use forge_types::{
    ChatPayload, EventId, PermissionRung, PlatformId, UserBadge, authored_by_connected_bot,
    requested_chat_target,
};
use serde::Deserialize;
use tokio::time::Instant;

use forge_audience_state::{AttemptOrigin, ChatLine, EchoSpeaker, EchoVerdict, OwnChatSends};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatAuthor {
    Audience,
    ConcurrentWithForge,
    PossiblyForge,
    Forge,
}

impl ChatAuthor {
    pub(crate) fn may_be_forge(self) -> bool {
        matches!(self, Self::Forge | Self::PossiblyForge)
    }
}

#[derive(Default)]
pub(crate) struct ChatAuthorship {
    sends: OwnChatSends,
    last_judged: Option<(EventId, ChatAuthor)>,
}

impl ChatAuthorship {
    pub(crate) fn observe(&mut self, event: &Event) {
        self.track_send(event);
        self.author_of(event);
    }

    fn track_send(&mut self, event: &Event) {
        let now = Instant::now().into_std();
        if let Some(request) = automation_request(event) {
            let requested = request.target.as_deref().and_then(requested_chat_target);
            for platform in PlatformId::ALL {
                if requested.is_none_or(|wire| PlatformId::from_wire(wire) == Some(platform)) {
                    self.sends
                        .record(platform, event.id, &request.message, None, now);
                }
            }
            return;
        }
        let Some(platform) = event.source.to_platform_id() else {
            return;
        };
        if let Some(CorrelatedChatSendAttempt {
            attempt: ChatSendAttempt {
                message, sent_as, ..
            },
            outcomes_caused_by,
        }) = CorrelatedChatSendAttempt::from_event(event)
        {
            let origin = match outcomes_caused_by {
                Some(request) => AttemptOrigin::Routed { request },
                None => AttemptOrigin::Direct { attempt: event.id },
            };
            self.sends
                .attempted(platform, origin, &message, sent_as, now);
            return;
        }
        let Some(origin) = event.caused_by else {
            return;
        };
        if let Some(sent) = ChatSent::from_event(event) {
            let sender = sent.sent_as.map(|acting| acting.role);
            self.sends
                .delivered(platform, origin, sent.message_id, sender, now);
        } else if let Some(failed) = ChatSendFailed::from_event(event) {
            match failed.delivery {
                FailedDelivery::NotDelivered => self.sends.abandon(platform, origin),
                FailedDelivery::Unconfirmed => self.sends.unconfirmed(platform, origin, now),
            }
        }
    }

    pub(crate) fn author_of(&mut self, event: &Event) -> ChatAuthor {
        if let Some((judged, author)) = self.last_judged
            && judged == event.id
        {
            return author;
        }
        let connected_bot = authored_by_connected_bot(&event.payload);
        let verdict = if event.is_rehearsal() {
            EchoVerdict::Unrelated
        } else {
            self.judge_echo(event, connected_bot)
        };
        let author = match verdict {
            _ if connected_bot => ChatAuthor::Forge,
            EchoVerdict::Claimed => ChatAuthor::Forge,
            EchoVerdict::Possible => ChatAuthor::PossiblyForge,
            EchoVerdict::Concurrent => ChatAuthor::ConcurrentWithForge,
            EchoVerdict::Unrelated => ChatAuthor::Audience,
        };
        self.last_judged = Some((event.id, author));
        author
    }

    fn judge_echo(&mut self, event: &Event, connected_bot: bool) -> EchoVerdict {
        let Some(platform) = event.source.to_platform_id() else {
            return EchoVerdict::Unrelated;
        };
        let Some(chat) = chat_line(event) else {
            return EchoVerdict::Unrelated;
        };
        let speaker = EchoSpeaker {
            broadcaster: PermissionRung::from_badges(&chat.badges) == PermissionRung::Broadcaster,
            connected_bot,
            bot_badge: chat.badges.contains(&UserBadge::Bot),
        };
        let line = ChatLine {
            message_id: &chat.platform_msg_id,
            segments: &chat.segments,
            speaker,
        };
        self.sends.judge(platform, &line, Instant::now().into_std())
    }
}

fn automation_request(event: &Event) -> Option<ChatSendRequest> {
    if event.caused_by.is_none() || !matches!(event.source, EventSource::Core | EventSource::Rhai) {
        return None;
    }
    ChatSendRequest::from_event(event).filter(|request| request.whisper_to_login.is_none())
}

fn chat_line(event: &Event) -> Option<ChatPayload> {
    event
        .payload
        .get(ChatPayload::KEY)
        .and_then(|value| ChatPayload::deserialize(value).ok())
        .filter(|chat| !chat.is_event)
}
