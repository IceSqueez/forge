use forge_events::{DeliveryLane, Event, EventSource};
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, ChatTriggerFamily, EventFilter,
    EventRole, FIRST_CHATTERS_ONLY, FormField, KindPlatformContract, TriggerCatalogEntry,
    TriggerCategory, TriggerKindDescriptor, TriggerVariables, admits_chatter,
    chat_message_condition, first_chatters_only_field,
};
use forge_types::{DeclaredVariable, PlatformId, TriggerConfig, UserText, Variant, VariantKind};

use super::payload_read::{self, kick_actor};
use crate::vocabulary::fields::chat as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct ChatDescriptor;

impl TriggerCatalogEntry for ChatDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Chat
    }

    fn label(&self) -> &str {
        "Chat message"
    }

    fn summary(&self) -> &str {
        "Fires for every message posted in Kick live chat"
    }

    fn search_text(&self) -> &str {
        "kick chat message trigger any incoming live"
    }

    fn icon_name(&self) -> &str {
        "message-circle"
    }
}

impl TriggerKindDescriptor for ChatDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHAT_MESSAGE_SENT
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn default_config(&self) -> TriggerConfig {
        TriggerConfig::from([(FIRST_CHATTERS_ONLY.to_owned(), Variant::Bool(false))])
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![first_chatters_only_field()]
    }

    fn condition_display(&self, config: &TriggerConfig) -> UserText {
        chat_message_condition(config)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::CHAT_MESSAGE_SENT.to_owned()),
        }
    }

    fn event_role(&self) -> Option<EventRole> {
        Some(EventRole::ChatMessage)
    }

    fn matches_trigger(&self, config: &TriggerConfig, event: &Event) -> bool {
        admits_chatter(config, event)
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(with_sender_aliases(chat_line_variables()))
    }

    fn chat_trigger_family(&self) -> Option<ChatTriggerFamily> {
        Some(ChatTriggerFamily::Message)
    }

    fn delivery_lane(&self) -> DeliveryLane {
        DeliveryLane::Bulk
    }
}

pub(super) fn chat_line_variables() -> TriggerVariables {
    TriggerVariables::new()
        .actor(kick_actor(ActorRole::Principal), sender_identity)
        .message_text(|event| payload_read::text(event, fields::CONTENT))
        .first_chat_message()
        .chat_message_id(|event| payload_read::text(event, fields::MESSAGE_ID))
        .event_specific(
            DeclaredVariable {
                name: variables::chat::COLOR.to_owned(),
                kind: VariantKind::String,
                synthesis: None,
            },
            |event| Variant::String(sender_color(event)),
        )
        .chat_author_look(|_| None)
        .event_specific(
            DeclaredVariable {
                name: variables::chat::REPLY_TO_ID.to_owned(),
                kind: VariantKind::String,
                synthesis: None,
            },
            |event| Variant::String(payload_read::text(event, fields::REPLY_TO_MESSAGE_ID)),
        )
}

pub(super) fn with_sender_aliases(variables: TriggerVariables) -> TriggerVariables {
    variables
        .legacy(
            variables::legacy::SENDER_ID,
            CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
        )
        .legacy(
            variables::legacy::USERNAME,
            CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
        )
        .legacy(
            variables::legacy::DISPLAY_NAME,
            CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
        )
        .legacy(variables::legacy::CONTENT, CanonicalVariable::MessageText)
}

pub(super) fn sender_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::SENDER))
}

pub(super) fn sender_color(event: &Event) -> String {
    payload_read::nested_text(event.payload.get(fields::SENDER), fields::COLOR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pusher::normalize::ChatAuthors;
    use forge_types::ChatViewer;

    use serde_json::json;

    fn chat_event(payload: serde_json::Value) -> Event {
        Event::new(EventSource::Kick, "kick.chat.message.sent", payload)
    }

    fn a_message_from_a_named_viewer() -> Event {
        chat_event(json!({
            "message_id": "msg-1",
            "content": "hello stream",
            "reply_to_message_id": null,
            "sender": {
                "id": 42,
                "username": "viewer_slug",
                "display_name": "Viewer Display",
                "color": "#00FF00"
            }
        }))
    }

    #[test]
    fn a_kick_chat_message_publishes_no_emote_codes() {
        let event = Event::new(
            EventSource::Kick,
            "kick.chat.message.sent",
            serde_json::json!({
                "message_text": "LUL",
                "content": "LUL",
                forge_types::ChatPayload::KEY: {
                    "platform_msg_id": "m-1",
                    "author": "viewer",
                    "author_color": null,
                    "segments": [{ "type": "emote", "id": "1", "name": "LUL" }],
                    "badges": [],
                    "is_event": false,
                    "event_detail": null,
                },
            }),
        );

        let stack = ChatDescriptor.build_arg_stack(&event);

        assert_eq!(stack.get("message_emotes"), None);
    }

    #[test]
    fn the_login_and_the_display_name_never_swap_slots() {
        let stack = ChatDescriptor.build_arg_stack(&a_message_from_a_named_viewer());
        for (name, value) in [
            ("user_id", "42"),
            ("user_login", "viewer_slug"),
            ("user_name", "Viewer Display"),
            ("user_platform", "kick"),
            ("message_text", "hello stream"),
        ] {
            assert_eq!(
                stack.get(name),
                Some(&Variant::String(value.to_owned())),
                "'{name}'"
            );
        }
    }

    #[test]
    fn a_sender_the_wire_gives_no_display_name_is_shown_under_the_login_in_every_name_slot() {
        let stack = ChatDescriptor.build_arg_stack(&chat_event(json!({
            "content": "hi",
            "sender": { "id": 42, "username": "viewer_slug", "display_name": "" }
        })));
        for name in ["user_name", "user_login", "display_name"] {
            assert_eq!(
                stack.get(name),
                Some(&Variant::String("viewer_slug".to_owned())),
                "'{name}'"
            );
        }
    }

    #[test]
    fn the_message_envelope_fields_are_read_straight_from_the_payload() {
        for (reply_wire, expected_reply) in [
            (json!("parent-99"), "parent-99"),
            (json!(null), ""),
            (json!(7), ""),
        ] {
            let stack = ChatDescriptor.build_arg_stack(&chat_event(json!({
                "message_id": "msg-1",
                "content": "hello stream",
                "reply_to_message_id": reply_wire.clone(),
                "sender": { "id": 42, "color": "#00FF00" }
            })));
            assert_eq!(
                stack.get("reply_to_id"),
                Some(&Variant::String(expected_reply.to_owned())),
                "reply wire {reply_wire}"
            );
            for name in ["message_id", "chat.message_id"] {
                assert_eq!(
                    stack.get(name),
                    Some(&Variant::String("msg-1".to_owned())),
                    "'{name}'"
                );
            }
            assert_eq!(
                stack.get("color"),
                Some(&Variant::String("#00FF00".to_owned()))
            );
        }
    }

    #[test]
    fn the_first_time_chatter_filter_admits_only_a_viewers_first_message() {
        let filtered = TriggerConfig::from([(FIRST_CHATTERS_ONLY.to_owned(), Variant::Bool(true))]);
        for (config, first_message, admitted) in [
            (ChatDescriptor.default_config(), false, true),
            (filtered.clone(), true, true),
            (filtered, false, false),
        ] {
            let mut event = a_message_from_a_named_viewer();
            ChatViewer {
                first_message,
                ..ChatViewer::new("42", "viewer")
            }
            .attach(&mut event.payload);
            assert_eq!(
                ChatDescriptor.matches_trigger(&config, &event),
                admitted,
                "config {config:?} first {first_message}"
            );
        }
    }

    const STREAMER_USER_ID: u64 = 7;

    fn a_received_pusher_line(identity: serde_json::Value) -> Event {
        crate::pusher::chat::build_event(
            "App\\Events\\ChatMessageEvent",
            json!({
                "id": "msg-1",
                "chatroom_id": 12345,
                "content": "hello stream",
                "type": "message",
                "sender": {
                    "id": 42,
                    "username": "viewer_slug",
                    "slug": "viewer_slug",
                    "identity": identity
                }
            }),
            ChatAuthors::of_streamer(STREAMER_USER_ID),
        )
        .expect("a chat frame builds an event")
    }

    #[test]
    fn a_received_line_publishes_the_identity_color_as_both_the_name_color_and_the_legacy_color() {
        let event = a_received_pusher_line(json!({ "color": "#75FD46", "badges": [] }));

        let stack = ChatDescriptor.build_arg_stack(&event);

        assert_eq!(
            (stack.get("user_color"), stack.get("color")),
            (
                Some(&Variant::String("#75FD46".to_owned())),
                Some(&Variant::String("#75FD46".to_owned()))
            )
        );
    }

    #[test]
    fn a_received_line_publishes_the_senders_badges_and_an_empty_avatar() {
        let event = a_received_pusher_line(json!({
            "color": "#75FD46",
            "badges": [
                { "type": "moderator", "text": "Moderator" },
                { "type": "subscriber", "text": "Subscriber", "count": 4 },
            ]
        }));

        let stack = ChatDescriptor.build_arg_stack(&event);

        assert_eq!(
            (stack.get("user_badges"), stack.get("user_avatar")),
            (
                Some(&Variant::String("MOD SUB".to_owned())),
                Some(&Variant::String(String::new()))
            )
        );
    }
}
