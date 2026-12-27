use forge_events::{Event, EventSource};
use forge_registry::{
    ActorRole, ActorSlot, COMMAND_CASE_SENSITIVE_KEY, COMMAND_PHRASE_KEY, CanonicalVariable,
    ChatTriggerFamily, EventFilter, EventRole, FormField, KindPlatformContract, SubActionConfigExt,
    TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor, TriggerVariables,
    command_phrase_matches,
};
use forge_types::{PlatformId, TriggerConfig, UserText, Variant};

use super::payload_read::{self, author_avatar_url, youtube_actor};
use crate::vocabulary::fields::chat as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct ChatCommandDescriptor;

impl TriggerCatalogEntry for ChatCommandDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Chat
    }

    fn label(&self) -> &str {
        "Chat command"
    }

    fn summary(&self) -> &str {
        "Fires when a YouTube chat message matches a command phrase"
    }

    fn search_text(&self) -> &str {
        "youtube chat command trigger phrase prefix live"
    }

    fn icon_name(&self) -> &str {
        "terminal-2"
    }
}

impl TriggerKindDescriptor for ChatCommandDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHAT_COMMAND
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::YouTube)
    }

    fn default_config(&self) -> TriggerConfig {
        let mut cfg = TriggerConfig::new();
        cfg.insert(
            COMMAND_PHRASE_KEY.to_owned(),
            Variant::String("!command".to_owned()),
        );
        cfg.insert(COMMAND_CASE_SENSITIVE_KEY.to_owned(), Variant::Bool(false));
        cfg
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![
            FormField::Text {
                key: COMMAND_PHRASE_KEY,
                label: "Command phrase",
                placeholder: "!command",
            },
            FormField::Toggle {
                key: COMMAND_CASE_SENSITIVE_KEY,
                label: "Case sensitive",
            },
        ]
    }

    fn condition_display(&self, config: &TriggerConfig) -> UserText {
        forge_registry::chat_command_condition(config)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::YouTube),
            kind_prefix: Some(event_kinds::CHAT_MESSAGE.to_owned()),
        }
    }

    fn event_role(&self) -> Option<EventRole> {
        Some(EventRole::ChatMessage)
    }

    fn matches_trigger(&self, config: &TriggerConfig, event: &Event) -> bool {
        let phrase = config.str(COMMAND_PHRASE_KEY).unwrap_or("");

        if phrase.is_empty() {
            return false;
        }

        let case_sensitive = config.bool(COMMAND_CASE_SENSITIVE_KEY).unwrap_or(false);

        let message = event
            .payload
            .get(fields::MESSAGE_TEXT)
            .and_then(|v| v.as_str())
            .unwrap_or("");

        command_phrase_matches(message, phrase, case_sensitive)
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(
                    youtube_actor(ActorRole::Principal),
                    payload_read::author_identity,
                )
                .message_text(|event| payload_read::text(event, fields::MESSAGE_TEXT))
                .first_chat_message()
                .chat_message_id(|event| payload_read::text(event, fields::MESSAGE_ID))
                .chat_author_look(author_avatar_url)
                .command_line(|event| payload_read::text(event, fields::MESSAGE_TEXT))
                .legacy(
                    variables::sender::DISPLAY_NAME,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
                )
                .legacy(
                    variables::sender::CHANNEL_ID,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
                ),
        )
    }

    fn chat_trigger_family(&self) -> Option<ChatTriggerFamily> {
        Some(ChatTriggerFamily::Command)
    }
}

#[cfg(test)]
mod tests {
    use forge_registry::kind_matches_prefix;
    use forge_types::{ChatViewer, SynthesisHint};
    use rstest::rstest;

    use super::*;

    fn make_config(phrase: &str, case_sensitive: bool) -> TriggerConfig {
        let mut config = TriggerConfig::new();
        config.insert(
            COMMAND_PHRASE_KEY.to_owned(),
            Variant::String(phrase.to_owned()),
        );
        config.insert(
            COMMAND_CASE_SENSITIVE_KEY.to_owned(),
            Variant::Bool(case_sensitive),
        );
        config
    }

    fn chat_line(message: &str) -> Event {
        Event::new(
            EventSource::YouTube,
            "youtube.chat.message",
            serde_json::json!({
                "message_id": "LCC.cmd-1",
                "message_text": message,
                "author": { "display_name": "Viewer", "channel_id": "UCabc" }
            }),
        )
    }

    fn published_chat_line(message: &str) -> Event {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/published_chat_message.json"
        ))
        .unwrap();
        let mut payload = fixture["payload"].clone();
        payload["message_text"] = serde_json::Value::String(message.to_owned());
        Event::new(
            serde_json::from_value(fixture["source"].clone()).unwrap(),
            fixture["kind"].as_str().unwrap(),
            payload,
        )
    }

    mod event_filter {
        use super::*;

        #[test]
        fn admits_published_chat_line() {
            let event = published_chat_line("!roll 1d6");
            let filter = ChatCommandDescriptor.event_filter();

            assert_eq!(filter.source, Some(event.source));
            assert!(kind_matches_prefix(
                &event.kind,
                filter.kind_prefix.as_deref().unwrap()
            ));
        }
    }

    mod matches_trigger {
        use super::*;

        #[test]
        fn accepts_published_chat_line_with_phrase() {
            assert!(ChatCommandDescriptor.matches_trigger(
                &make_config("!roll", false),
                &published_chat_line("!roll 1d6")
            ));
        }

        #[test]
        fn rejects_empty_phrase() {
            assert!(
                !ChatCommandDescriptor
                    .matches_trigger(&make_config("", false), &chat_line("!anything"))
            );
        }

        #[rstest]
        #[case::insensitive_accepts_other_case(false, true)]
        #[case::sensitive_rejects_other_case(true, false)]
        fn honours_case_sensitive_flag(#[case] case_sensitive: bool, #[case] expected: bool) {
            assert_eq!(
                ChatCommandDescriptor.matches_trigger(
                    &make_config("!roll", case_sensitive),
                    &chat_line("!Roll 1d6")
                ),
                expected
            );
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_author_avatar() {
            let stack = ChatCommandDescriptor.build_arg_stack(&published_chat_line("!roll 1d6"));

            assert_eq!(
                stack.get("user_avatar"),
                Some(&Variant::String("https://yt3.ggpht.com/avatar".to_owned()))
            );
        }

        #[test]
        fn publishes_command_name_and_args() {
            let stack = ChatCommandDescriptor.build_arg_stack(&chat_line("!roll 1d6"));
            assert_eq!(
                (stack.get("command_name"), stack.get("command.args")),
                (
                    Some(&Variant::String("roll".to_owned())),
                    Some(&Variant::Array(vec![Variant::String("1d6".to_owned())])),
                )
            );
        }

        #[test]
        fn publishes_sender_text_and_message_id() {
            let stack = ChatCommandDescriptor.build_arg_stack(&chat_line("!roll 1d6"));
            for (name, value) in [
                ("user_id", "UCabc"),
                ("user_name", "Viewer"),
                ("message_text", "!roll 1d6"),
                ("message_id", "LCC.cmd-1"),
                ("chat.message_id", "LCC.cmd-1"),
            ] {
                assert_eq!(
                    stack.get(name),
                    Some(&Variant::String(value.to_owned())),
                    "'{name}'"
                );
            }
        }

        #[rstest]
        #[case::first(true)]
        #[case::repeat(false)]
        fn publishes_first_message_flag(#[case] first_message: bool) {
            let mut event = chat_line("!roll 1d6");
            ChatViewer {
                first_message,
                ..ChatViewer::new("UCabc", "Viewer")
            }
            .attach(&mut event.payload);

            let stack = ChatCommandDescriptor.build_arg_stack(&event);

            assert_eq!(
                stack.get("first_message"),
                Some(&Variant::Bool(first_message))
            );
        }
    }

    mod output_schema {
        use super::*;

        #[test]
        fn hints_message_text_as_message() {
            let schema = ChatCommandDescriptor.output_schema().unwrap();

            let first_message_hinted = schema
                .variables
                .iter()
                .find(|v| v.synthesis == Some(SynthesisHint::Message))
                .map(|v| v.name.as_str());

            assert_eq!(first_message_hinted, Some("message_text"));
        }
    }
}
