use std::collections::{HashMap, VecDeque};

use forge_events::Event;
use forge_types::{
    ChatModerationAction, ChatModerationPayload, ChatPayload, ChatViewer, PlatformId,
    UnifiedChatRow,
};
use serde::Deserialize;
use time::OffsetDateTime;

const DEDUP_WINDOW: usize = 500;

pub enum ChatRecord {
    Row(UnifiedChatRow),
    Moderation {
        source: PlatformId,
        action: ChatModerationAction,
        at: OffsetDateTime,
    },
}

#[derive(Default)]
pub struct ChatRecordMapper {
    dedup: HashMap<PlatformId, VecDeque<String>>,
}

impl ChatRecordMapper {
    pub fn map(&mut self, event: &Event) -> Option<ChatRecord> {
        if let Some(row) = try_map_chat_event(event, &mut self.dedup) {
            return Some(ChatRecord::Row(row));
        }
        try_map_moderation_event(event).map(|(source, action)| ChatRecord::Moderation {
            source,
            action,
            at: event.timestamp,
        })
    }
}

fn read_payload<'v, T: Deserialize<'v>>(ev: &Event, value: &'v serde_json::Value) -> Option<T> {
    match T::deserialize(value) {
        Ok(payload) => Some(payload),
        Err(error) => {
            tracing::warn!(kind = %ev.kind, %error, "chat payload could not be read; row dropped");
            None
        }
    }
}

fn try_map_moderation_event(ev: &Event) -> Option<(PlatformId, ChatModerationAction)> {
    let source = ev.source.to_platform_id()?;
    let value = ev.payload.get(ChatModerationPayload::KEY)?;
    let payload = read_payload::<ChatModerationPayload>(ev, value)?;
    Some((source, payload.action))
}

fn try_map_chat_event(
    ev: &Event,
    dedup: &mut HashMap<PlatformId, VecDeque<String>>,
) -> Option<UnifiedChatRow> {
    let source = ev.source.to_platform_id()?;
    let chat_value = ev.payload.get(ChatPayload::KEY)?;
    let payload = read_payload::<ChatPayload>(ev, chat_value)?;

    let window = dedup.entry(source).or_default();
    if window.contains(&payload.platform_msg_id) {
        return None;
    }
    if window.len() >= DEDUP_WINDOW {
        window.pop_front();
    }
    window.push_back(payload.platform_msg_id.clone());

    let author_color = payload
        .author_color
        .as_deref()
        .and_then(ChatPayload::parse_color);

    Some(UnifiedChatRow {
        id: payload.platform_msg_id,
        event_id: ev.id,
        source,
        received_at: ev.timestamp,
        author: payload.author,
        author_id: ChatViewer::read(&ev.payload).map(|viewer| viewer.id),
        author_color,
        body_segments: payload.segments,
        badges: payload.badges,
        is_event: payload.is_event,
        event_detail: payload.event_detail,
        moderation: payload.moderation,
    })
}
