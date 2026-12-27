use forge_events::Event;
use forge_registry::{ActorBlock, ActorIdentity, ActorRole, LoginSlot, TriggerVariables};
use forge_types::{ChatPayload, DeclaredVariable, PlatformId, Variant, VariantKind};

use crate::vocabulary::fields::chat as fields;

const CHATTER: ActorBlock = ActorBlock {
    role: ActorRole::Principal,
    platform: PlatformId::Twitch,
    login: LoginSlot::Declared,
};

pub(super) fn base_chat_variables() -> TriggerVariables {
    TriggerVariables::new()
        .actor(CHATTER, chatter_identity)
        .message_text(chat_message_text)
        .chat_message_id(chat_message_id)
        .event_specific(
            DeclaredVariable {
                name: "channel".to_owned(),
                kind: VariantKind::String,
                synthesis: None,
            },
            |event| Variant::String(text_field(event, fields::CHANNEL)),
        )
        .chat_author_look(|_| None)
        .first_chat_message()
        .message_emotes()
        .message_emote_ids()
}

fn chatter_identity(event: &Event) -> ActorIdentity {
    ActorIdentity {
        id: user_field(event, fields::USER_ID),
        display_name: user_field(event, fields::USER_DISPLAY_NAME),
        login: Some(user_field(event, fields::USER_LOGIN)),
    }
}

pub(super) fn chat_message_text(event: &Event) -> String {
    text_field(event, fields::MESSAGE)
}

fn chat_message_id(event: &Event) -> String {
    event
        .payload
        .get(ChatPayload::KEY)
        .and_then(|chat| serde_json::from_value::<ChatPayload>(chat.clone()).ok())
        .map(|chat| chat.platform_msg_id)
        .unwrap_or_default()
}

fn text_field(event: &Event, key: &str) -> String {
    event
        .payload
        .get(key)
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_owned()
}

fn user_field(event: &Event, key: &str) -> String {
    event
        .payload
        .get(fields::USER)
        .and_then(|user| user.get(key))
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text, texts, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use forge_types::ArgStack;
    use rstest::rstest;

    fn chat_payload(display_name: serde_json::Value) -> Event {
        twitch_event(
            "twitch.channel.chat.message",
            serde_json::json!({
                "channel": "streamer",
                "user": {
                    "login": "loyalfan",
                    "id": "222",
                    "display_name": display_name,
                    "roles": [],
                },
                "message": "!quote hello there",
                "badges": [],
                "color": "#FF0000",
                "_chat_viewer": { "id": "222", "name": "loyalfan", "first_message": true },
                "_chat": {
                    "platform_msg_id": "m-1",
                    "author": "loyalfan",
                    "author_color": "#FF0000",
                    "segments": [
                        { "type": "text", "text": "!quote hello there " },
                        { "type": "emote", "id": "425618", "name": "LUL" },
                    ],
                    "badges": [
                        { "kind": "moderator" },
                        { "kind": "subscriber", "months": 3 },
                    ],
                    "is_event": false,
                    "event_detail": null,
                },
            }),
        )
    }

    fn chat_args(display_name: serde_json::Value) -> ArgStack {
        base_chat_variables().arg_stack(&chat_payload(display_name))
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_every_chat_variable() {
            let stack = chat_args(serde_json::json!("LoyalFan"));
            let expected = [
                ("user_id", text("222")),
                ("user_name", text("LoyalFan")),
                ("user_login", text("loyalfan")),
                ("user_platform", text("twitch")),
                ("message_text", text("!quote hello there")),
                ("message_id", text("m-1")),
                ("chat.message_id", text("m-1")),
                ("channel", text("streamer")),
                ("user_badges", text("MOD SUB")),
                ("user_badge_images", text("[]")),
                ("user_color", text("#FF0000")),
                ("user_avatar", text("")),
                ("first_message", Variant::Bool(true)),
                ("message_emotes", texts(&["LUL"])),
                (
                    "message_emote_ids",
                    Variant::Object([("LUL".to_owned(), text("425618"))].into()),
                ),
            ];
            assert_eq!(
                stack.snapshot(),
                expected
                    .into_iter()
                    .map(|(name, value)| (name.to_owned(), value))
                    .collect()
            );
        }

        #[rstest]
        #[case::empty(serde_json::json!(""))]
        #[case::null(serde_json::json!(null))]
        fn names_chatter_by_login_without_display_name(#[case] display_name: serde_json::Value) {
            assert_eq!(
                chat_args(display_name).get("user_name"),
                Some(&text("loyalfan"))
            );
        }

        #[rstest]
        #[case::message(&crate::triggers::chat_message::SPEC)]
        #[case::command(&crate::triggers::chat_command::SPEC)]
        #[case::cheer_message(&crate::triggers::chat_cheer_message::SPEC)]
        #[case::shared_chat_message(&crate::triggers::shared_chat_message::SPEC)]
        fn chat_trigger_publishes_chat_block(#[case] descriptor: &dyn TriggerKindDescriptor) {
            let stack = stack_of(
                descriptor,
                serde_json::json!({ "user": { "login": "bob", "id": "456" }, "message": "hi there" }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user_login", text("bob")),
                    ("message_text", text("hi there")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }

    mod schema {
        use super::*;

        #[test]
        fn declares_canonical_names_first() {
            let declared: Vec<String> = base_chat_variables()
                .schema()
                .variables
                .into_iter()
                .map(|variable| variable.name)
                .collect();
            assert_eq!(
                declared,
                [
                    "user_id",
                    "user_name",
                    "user_login",
                    "user_platform",
                    "message_text",
                    "message_id",
                    "channel",
                    "user_badges",
                    "user_badge_images",
                    "user_color",
                    "user_avatar",
                    "first_message",
                    "message_emotes",
                    "message_emote_ids",
                    "chat.message_id",
                ]
            );
        }
    }
}
