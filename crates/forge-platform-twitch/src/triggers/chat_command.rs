use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{
    COMMAND_CASE_SENSITIVE_KEY, COMMAND_PHRASE_KEY, ChatTriggerFamily, EventRole, FormField,
    SubActionConfigExt, TriggerCategory, TriggerVariables, command_phrase_matches,
};
use forge_types::{TriggerConfig, UserText, Variant};

use super::chat_arg_stack::{base_chat_variables, chat_message_text};
use crate::vocabulary::fields::chat as fields;

fn default_config() -> TriggerConfig {
    let mut cfg = TriggerConfig::new();
    cfg.insert(
        COMMAND_PHRASE_KEY.to_owned(),
        Variant::String("!command".to_owned()),
    );
    cfg.insert(COMMAND_CASE_SENSITIVE_KEY.to_owned(), Variant::Bool(false));
    cfg
}

fn config_fields() -> Vec<FormField> {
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

fn condition_display(config: &TriggerConfig) -> UserText {
    forge_registry::chat_command_condition(config)
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    let phrase = config.str(COMMAND_PHRASE_KEY).unwrap_or("");

    if phrase.is_empty() {
        return false;
    }

    let case_sensitive = config.bool(COMMAND_CASE_SENSITIVE_KEY).unwrap_or(false);

    let message = event
        .payload
        .get(fields::MESSAGE)
        .and_then(|v| v.as_str())
        .unwrap_or("");

    command_phrase_matches(message, phrase, case_sensitive)
}

fn variables() -> Option<TriggerVariables> {
    Some(base_chat_variables().command_line(chat_message_text))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHAT_COMMAND,
    category: TriggerCategory::Chat,
    label: "Chat command",
    summary: "Fires when a chat message matches a command phrase",
    search_text: "twitch chat command trigger phrase prefix",
    icon: "terminal-2",
    kind: event_kinds::CHANNEL_CHAT_MESSAGE,
    variables,
    matches,
    default_config,
    config_fields,
    condition_display,
    chat_family: Some(ChatTriggerFamily::Command),
    event_role: Some(EventRole::ChatMessage),
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{config, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn command_config(phrase: &str, case_sensitive: bool) -> TriggerConfig {
        config(&[
            (COMMAND_PHRASE_KEY, text(phrase)),
            (COMMAND_CASE_SENSITIVE_KEY, Variant::Bool(case_sensitive)),
        ])
    }

    fn chat_event(message: &str) -> Event {
        twitch_event(
            "twitch.channel.chat.message",
            serde_json::json!({
                "user": { "login": "viewer", "id": "123", "roles": [] },
                "message": message,
            }),
        )
    }

    mod matching {
        use super::*;

        #[rstest]
        #[case::insensitive_other_case("!quote", false, "!Quote something", true)]
        #[case::sensitive_same_case("!quote", true, "!quote arg", true)]
        #[case::sensitive_other_case("!quote", true, "!Quote arg", false)]
        #[case::not_leading("!quote", false, "hello !quote", false)]
        #[case::longer_command_sharing_prefix("!so", false, "!sound on", false)]
        #[case::empty_phrase("", false, "!anything", false)]
        fn phrase_fires_only_as_leading_command(
            #[case] phrase: &str,
            #[case] case_sensitive: bool,
            #[case] message: &str,
            #[case] fires: bool,
        ) {
            assert_eq!(
                SPEC.matches_trigger(
                    &command_config(phrase, case_sensitive),
                    &chat_event(message)
                ),
                fires
            );
        }
    }

    mod schema {
        use super::*;

        #[test]
        fn hints_message_text_as_first_message_variable() {
            let schema = SPEC.output_schema().unwrap();

            let first_message_hinted = schema
                .variables
                .iter()
                .find(|v| v.synthesis == Some(forge_types::SynthesisHint::Message))
                .map(|v| v.name.as_str());

            assert_eq!(first_message_hinted, Some("message_text"));
        }
    }
}
