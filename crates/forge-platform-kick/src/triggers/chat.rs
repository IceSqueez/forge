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

    fn message_from_named_viewer() -> Event {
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

    const STREAMER_USER_ID: u64 = 7;

    fn received_pusher_line(identity: serde_json::Value) -> Event {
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

    mod arg_stack {
        use super::*;

        use rstest::rstest;

        #[test]
        fn omits_message_emotes() {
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
        fn keeps_login_apart_from_display_name() {
            let stack = ChatDescriptor.build_arg_stack(&message_from_named_viewer());
            let names = [
                "user_id",
                "user_login",
                "user_name",
                "user_platform",
                "message_text",
            ];

            assert_eq!(
                names.map(|name| stack.get(name).cloned()),
                [
                    "42",
                    "viewer_slug",
                    "Viewer Display",
                    "kick",
                    "hello stream"
                ]
                .map(|value| Some(Variant::String(value.to_owned())))
            );
        }

        #[test]
        fn name_slot_falls_back_to_login_without_display_name() {
            let stack = ChatDescriptor.build_arg_stack(&chat_event(json!({
                "content": "hi",
                "sender": { "id": 42, "username": "viewer_slug", "display_name": "" }
            })));
            let names = ["user_name", "user_login", "display_name"];

            assert_eq!(
                names.map(|name| stack.get(name).cloned()),
                [(); 3].map(|()| Some(Variant::String("viewer_slug".to_owned())))
            );
        }

        #[rstest]
        #[case::string(json!("parent-99"), "parent-99")]
        #[case::null(json!(null), "")]
        fn reply_to_id_reads_only_string(
            #[case] reply_wire: serde_json::Value,
            #[case] expected_reply: &str,
        ) {
            let stack = ChatDescriptor.build_arg_stack(&chat_event(json!({
                "content": "hello stream",
                "reply_to_message_id": reply_wire,
            })));
            assert_eq!(
                stack.get("reply_to_id"),
                Some(&Variant::String(expected_reply.to_owned()))
            );
        }

        #[test]
        fn reads_envelope_field_from_payload() {
            let stack = ChatDescriptor.build_arg_stack(&chat_event(json!({
                "message_id": "msg-1",
                "content": "hello stream",
                "sender": { "id": 42, "color": "#00FF00" }
            })));
            let names = ["message_id", "chat.message_id", "color"];

            assert_eq!(
                names.map(|name| stack.get(name).cloned()),
                ["msg-1", "msg-1", "#00FF00"].map(|value| Some(Variant::String(value.to_owned())))
            );
        }

        #[test]
        fn publishes_identity_color_under_both_names() {
            let event = received_pusher_line(json!({ "color": "#75FD46", "badges": [] }));

            let stack = ChatDescriptor.build_arg_stack(&event);

            assert_eq!(
                (stack.get("user_color"), stack.get("color")),
                (
                    Some(&Variant::String("#75FD46".to_owned())),
                    Some(&Variant::String("#75FD46".to_owned()))
                )
            );
        }

        fn badged_line() -> Event {
            received_pusher_line(json!({
                "color": "#75FD46",
                "badges": [
                    { "type": "moderator", "text": "Moderator" },
                    { "type": "subscriber", "text": "Subscriber", "count": 4 },
                ]
            }))
        }

        #[test]
        fn publishes_sender_badges() {
            let stack = ChatDescriptor.build_arg_stack(&badged_line());

            assert_eq!(
                stack.get("user_badges"),
                Some(&Variant::String("MOD SUB".to_owned()))
            );
        }

        #[test]
        fn publishes_empty_avatar() {
            let stack = ChatDescriptor.build_arg_stack(&badged_line());

            assert_eq!(
                stack.get("user_avatar"),
                Some(&Variant::String(String::new()))
            );
        }
    }

    mod first_chatters_filter {
        use super::*;

        use rstest::rstest;

        fn filtered() -> TriggerConfig {
            TriggerConfig::from([(FIRST_CHATTERS_ONLY.to_owned(), Variant::Bool(true))])
        }

        #[rstest]
        #[case::unfiltered_repeat(ChatDescriptor.default_config(), false, true)]
        #[case::filtered_first(filtered(), true, true)]
        #[case::filtered_repeat(filtered(), false, false)]
        fn admits_only_first_message_when_filtered(
            #[case] config: TriggerConfig,
            #[case] first_message: bool,
            #[case] admitted: bool,
        ) {
            let mut event = message_from_named_viewer();
            ChatViewer {
                first_message,
                ..ChatViewer::new("42", "viewer")
            }
            .attach(&mut event.payload);
            assert_eq!(ChatDescriptor.matches_trigger(&config, &event), admitted);
        }
    }
}
