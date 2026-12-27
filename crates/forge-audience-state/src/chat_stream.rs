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

#[cfg(test)]
mod tests {
    use forge_events::{Event, EventSource};
    use forge_types::{
        AuthorAccount, ChatModerationAction, ChatModerationPayload, ChatSegment, ModerationMarks,
        UserRemoval,
    };

    use rstest::rstest;

    use super::*;

    fn chat_event(source: EventSource, msg_id: &str) -> Event {
        let payload = ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: msg_id.to_string(),
            author: "user".to_string(),
            author_color: None,
            segments: vec![ChatSegment::Text {
                text: "hi".to_string(),
            }],
            badges: vec![],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::default(),
            mirrored: false,
        };
        Event::new(
            source,
            "chat.message",
            serde_json::json!({ (ChatPayload::KEY): serde_json::to_value(&payload).unwrap() }),
        )
    }

    fn moderation_event(source: EventSource, action: ChatModerationAction) -> Event {
        let payload = ChatModerationPayload { action };
        Event::new(
            source,
            "chat.moderation",
            serde_json::json!({ (ChatModerationPayload::KEY): serde_json::to_value(&payload).unwrap() }),
        )
    }

    fn row_id(record: Option<ChatRecord>) -> Option<String> {
        match record {
            Some(ChatRecord::Row(row)) => Some(row.id),
            _ => None,
        }
    }

    fn mapped_row(event: &Event) -> UnifiedChatRow {
        let Some(ChatRecord::Row(row)) = ChatRecordMapper::default().map(event) else {
            panic!("a chat event must map to a row");
        };
        row
    }

    #[test]
    fn chat_event_maps_to_row_with_event_identity() {
        let event = chat_event(EventSource::Twitch, "msg-1");

        let row = mapped_row(&event);

        assert_eq!(
            (row.id.as_str(), row.source, row.event_id, row.received_at),
            ("msg-1", PlatformId::Twitch, event.id, event.timestamp)
        );
    }

    #[rstest]
    #[case::well_formed(Some(serde_json::json!({ "id": "v-1", "name": "Bob" })), Some("v-1"))]
    #[case::empty_id(Some(serde_json::json!({ "id": "", "name": "Bob" })), None)]
    #[case::numeric_id(Some(serde_json::json!({ "id": 7, "name": "Bob" })), None)]
    #[case::missing_block(None, None)]
    fn row_author_id_comes_from_well_formed_viewer_block(
        #[values(EventSource::Twitch, EventSource::YouTube, EventSource::Kick)] source: EventSource,
        #[case] block: Option<serde_json::Value>,
        #[case] expected: Option<&str>,
    ) {
        let mut event = chat_event(source, "msg");
        if let Some(block) = block {
            event.payload[ChatViewer::KEY] = block;
        }

        assert_eq!(mapped_row(&event).author_id.as_deref(), expected);
    }

    #[rstest]
    #[case::no_chat_key(Event::new(
        EventSource::Twitch,
        "chat.message",
        serde_json::json!({ "user": "foo", "text": "no chat key here" }),
    ))]
    #[case::malformed_payload(Event::new(
        EventSource::Twitch,
        "chat.message",
        serde_json::json!({ (ChatPayload::KEY): { "platform_msg_id": 7 } }),
    ))]
    #[case::core_chat(chat_event(EventSource::Core, "core-msg"))]
    #[case::core_moderation(moderation_event(EventSource::Core, ChatModerationAction::ClearChat))]
    fn unrelated_event_maps_to_nothing(#[case] event: Event) {
        assert!(ChatRecordMapper::default().map(&event).is_none());
    }

    mod dedup {
        use super::*;

        fn mapper_with_full_window() -> ChatRecordMapper {
            let mut mapper = ChatRecordMapper::default();
            for i in 0..DEDUP_WINDOW {
                mapper.map(&chat_event(EventSource::Twitch, &format!("id-{i}")));
            }
            mapper
        }

        #[test]
        fn drops_repeated_id_from_same_source() {
            let mut mapper = ChatRecordMapper::default();
            mapper.map(&chat_event(EventSource::Twitch, "dup"));

            assert!(
                mapper
                    .map(&chat_event(EventSource::Twitch, "dup"))
                    .is_none()
            );
        }

        #[test]
        fn keeps_same_id_from_other_source() {
            let mut mapper = ChatRecordMapper::default();
            mapper.map(&chat_event(EventSource::Twitch, "shared"));

            assert_eq!(
                row_id(mapper.map(&chat_event(EventSource::YouTube, "shared"))).as_deref(),
                Some("shared")
            );
        }

        #[test]
        fn full_window_remembers_oldest_id() {
            let mut mapper = mapper_with_full_window();

            assert!(
                mapper
                    .map(&chat_event(EventSource::Twitch, "id-0"))
                    .is_none()
            );
        }

        #[test]
        fn window_overflow_forgets_oldest_id() {
            let mut mapper = mapper_with_full_window();
            mapper.map(&chat_event(EventSource::Twitch, "one-past-the-window"));

            assert_eq!(
                row_id(mapper.map(&chat_event(EventSource::Twitch, "id-0"))).as_deref(),
                Some("id-0")
            );
        }
    }

    #[test]
    fn moderation_event_maps_to_mark_at_event_time() {
        let action = ChatModerationAction::RemoveUser {
            user_id: Some("u-1".to_string()),
            user_name: "bob".to_string(),
            removal: UserRemoval::Timeout,
        };
        let event = moderation_event(EventSource::Kick, action.clone());

        let Some(ChatRecord::Moderation {
            source,
            action: mapped,
            at,
        }) = ChatRecordMapper::default().map(&event)
        else {
            panic!("a moderation event must map to a mark");
        };

        assert_eq!(
            (source, mapped, at),
            (PlatformId::Kick, action, event.timestamp)
        );
    }
}
