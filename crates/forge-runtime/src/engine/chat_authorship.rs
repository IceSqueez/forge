use forge_events::{
    ChatSendAttempt, ChatSendFailed, ChatSendRequest, Event, EventSource, TypedEvent,
};
use forge_types::{
    ChatPayload, EventId, PermissionRung, PlatformId, authored_by_connected_bot,
    requested_chat_target,
};
use serde::Deserialize;
use tokio::time::Instant;

use crate::chat::own_chat_sends::OwnChatSends;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatAuthor {
    Audience,
    Forge,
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
        let now = Instant::now();
        if let Some(request) = automation_request(event) {
            let requested = request.target.as_deref().and_then(requested_chat_target);
            for platform in PlatformId::ALL {
                if requested.is_none_or(|wire| PlatformId::from_wire(wire) == Some(platform)) {
                    self.sends.record(platform, event.id, &request.message, now);
                }
            }
            return;
        }
        let Some(platform) = event.source.to_platform_id() else {
            return;
        };
        if let Some(attempt) = ChatSendAttempt::from_event(event) {
            self.sends.record(platform, event.id, &attempt.message, now);
        } else if event.kind == ChatSendFailed::KIND
            && let Some(origin) = event.caused_by
        {
            self.sends.abandon(platform, origin);
        }
    }

    pub(crate) fn author_of(&mut self, event: &Event) -> ChatAuthor {
        if let Some((judged, author)) = self.last_judged
            && judged == event.id
        {
            return author;
        }
        let connected_bot = authored_by_connected_bot(&event.payload);
        let claimed = !event.is_rehearsal() && self.claims_own_echo(event, connected_bot);
        let author = if connected_bot || claimed {
            ChatAuthor::Forge
        } else {
            ChatAuthor::Audience
        };
        self.last_judged = Some((event.id, author));
        author
    }

    fn claims_own_echo(&mut self, event: &Event, connected_bot: bool) -> bool {
        let Some(platform) = event.source.to_platform_id() else {
            return false;
        };
        let Some(line) = chat_line(event) else {
            return false;
        };
        let speaks_as_streamer =
            PermissionRung::from_badges(&line.badges) == PermissionRung::Broadcaster;
        if !connected_bot && !speaks_as_streamer {
            return false;
        }
        self.sends
            .claim_matching_or_oldest(platform, &line.segments, Instant::now())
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
