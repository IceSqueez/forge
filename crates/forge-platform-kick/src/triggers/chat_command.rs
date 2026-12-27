use forge_events::{Event, EventSource};
use forge_registry::{
    COMMAND_CASE_SENSITIVE_KEY, COMMAND_PHRASE_KEY, ChatTriggerFamily, EventFilter, EventRole,
    FormField, KindPlatformContract, SubActionConfigExt, TriggerCatalogEntry, TriggerCategory,
    TriggerKindDescriptor, TriggerVariables, command_phrase_matches,
};
use forge_types::{PlatformId, TriggerConfig, UserText, Variant};

use super::chat::{chat_line_variables, with_sender_aliases};
use super::payload_read;
use crate::vocabulary::fields::chat as fields;
use crate::vocabulary::{event_kinds, trigger_ids};

pub(crate) struct ChatCommandDescriptor;

impl TriggerCatalogEntry for ChatCommandDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Chat
    }

    fn label(&self) -> &str {
        "Chat command"
    }

    fn summary(&self) -> &str {
        "Fires when a Kick chat message starts with a command phrase"
    }

    fn search_text(&self) -> &str {
        "kick chat command trigger phrase prefix"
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
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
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
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::CHAT_MESSAGE_SENT.to_owned()),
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

        let content = payload_read::text(event, fields::CONTENT);

        command_phrase_matches(&content, phrase, case_sensitive)
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(with_sender_aliases(chat_line_variables().command_line(
            |event| payload_read::text(event, fields::CONTENT),
        )))
    }

    fn chat_trigger_family(&self) -> Option<ChatTriggerFamily> {
        Some(ChatTriggerFamily::Command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use forge_types::SynthesisHint;
    use serde_json::json;

    use crate::triggers::chat::ChatDescriptor;

    fn command_event(content: &str) -> Event {
        Event::new(
            EventSource::Kick,
            "kick.chat.message.sent",
            json!({
                "message_id": "msg-1",
                "content": content,
                "reply_to_message_id": "parent-99",
                "sender": {
                    "id": 42,
                    "username": "viewer_slug",
                    "display_name": "Viewer Display",
                    "color": "#00FF00"
                }
            }),
        )
    }

    fn config(phrase: &str, case_sensitive: bool) -> TriggerConfig {
        let mut cfg = TriggerConfig::new();
        cfg.insert(
            COMMAND_PHRASE_KEY.to_owned(),
            Variant::String(phrase.to_owned()),
        );
        cfg.insert(
            COMMAND_CASE_SENSITIVE_KEY.to_owned(),
            Variant::Bool(case_sensitive),
        );
        cfg
    }

    mod matches_trigger {
        use super::*;

        use rstest::rstest;

        #[rstest]
        #[case::insensitive_other_case("!roll", false, "!Roll 1d6", true)]
        #[case::sensitive_other_case("!roll", true, "!Roll 1d6", false)]
        #[case::sensitive_same_case("!roll", true, "!roll 1d6", true)]
        #[case::not_prefixed("!roll", false, "please !roll for me", false)]
        fn admits_content_prefixed_by_phrase(
            #[case] phrase: &str,
            #[case] case_sensitive: bool,
            #[case] content: &str,
            #[case] expected: bool,
        ) {
            assert_eq!(
                ChatCommandDescriptor
                    .matches_trigger(&config(phrase, case_sensitive), &command_event(content)),
                expected
            );
        }

        #[test]
        fn rejects_any_content_when_phrase_is_empty() {
            assert!(
                !ChatCommandDescriptor.matches_trigger(&config("", false), &command_event("!roll"))
            );
        }

        #[test]
        fn reads_content_not_message_field() {
            let event = Event::new(
                EventSource::Kick,
                "kick.chat.message.sent",
                json!({ "message": "!roll 1d6", "content": "" }),
            );
            assert!(!ChatCommandDescriptor.matches_trigger(&config("!roll", false), &event));
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn carries_plain_message_context() {
            let event = command_event("!so @someone hello");
            let plain = ChatDescriptor.build_arg_stack(&event);
            let command = ChatCommandDescriptor.build_arg_stack(&event);
            for (name, value) in plain.snapshot() {
                assert_eq!(
                    command.get(&name),
                    Some(&value),
                    "'{name}' drifted from the plain message trigger"
                );
            }
        }
    }

    mod output_schema {
        use super::*;

        #[test]
        fn hints_message_text_first_as_message() {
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
