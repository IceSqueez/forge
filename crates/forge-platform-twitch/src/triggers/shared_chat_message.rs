use super::spec::TwitchTriggerSpec;
use crate::vocabulary::trigger_ids;
use crate::vocabulary::{event_kinds, messages};
use forge_events::Event;
use forge_registry::{EventRole, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, SynthesisHint, TriggerConfig, UserText, Variant, VariantKind};

use super::chat_arg_stack::base_chat_variables;
use crate::vocabulary::fields::chat as chat_fields;

fn condition_display(_: &TriggerConfig) -> UserText {
    messages::CONDITION_ANY_SHARED_CHAT_MESSAGE.into()
}

fn matches(_config: &TriggerConfig, event: &Event) -> bool {
    !from_channel_field(event, chat_fields::FROM_CHANNEL_LOGIN).is_empty()
}

fn variables() -> Option<TriggerVariables> {
    Some(
        base_chat_variables()
            .event_specific(
                DeclaredVariable {
                    name: "chat.from_channel.login".to_owned(),
                    kind: VariantKind::String,
                    synthesis: Some(SynthesisHint::Username),
                },
                |event| Variant::String(from_channel_field(event, chat_fields::FROM_CHANNEL_LOGIN)),
            )
            .event_specific(
                DeclaredVariable {
                    name: "chat.from_channel.display_name".to_owned(),
                    kind: VariantKind::String,
                    synthesis: Some(SynthesisHint::DisplayName),
                },
                |event| {
                    Variant::String(from_channel_field(
                        event,
                        chat_fields::FROM_CHANNEL_DISPLAY_NAME,
                    ))
                },
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SHARED_CHAT_MESSAGE_RECEIVED,
    category: TriggerCategory::Chat,
    label: "Shared chat message",
    summary: "Fires when a message arrives via a Shared Chat session from another channel",
    search_text: "twitch shared chat session source channel cross-channel",
    icon: "messages",
    kind: event_kinds::CHANNEL_CHAT_MESSAGE,
    variables,
    matches,
    condition_display,
    event_role: Some(EventRole::ChatMessage),
    ..TwitchTriggerSpec::BASE
};

fn from_channel_field(event: &Event, key: &str) -> String {
    super::payload_read::nested_text(event, chat_fields::FROM_CHANNEL, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn chat_event(from_channel: Option<serde_json::Value>) -> Event {
        let mut payload = serde_json::json!({
            "user": { "login": "guest_viewer", "id": "42", "roles": [] },
            "message": "hi from over there",
        });
        if let Some(from_channel) = from_channel {
            payload["from_channel"] = from_channel;
        }
        twitch_event("twitch.channel.chat.message", payload)
    }

    mod matching {
        use super::*;

        #[rstest]
        #[case::with_login(Some(serde_json::json!({ "login": "other", "display_name": "Other" })), true)]
        #[case::no_source_channel(None, false)]
        #[case::empty_login(Some(serde_json::json!({ "login": "", "display_name": "Other" })), false)]
        #[case::login_missing(Some(serde_json::json!({ "display_name": "Other" })), false)]
        fn requires_source_channel_login(
            #[case] from_channel: Option<serde_json::Value>,
            #[case] fires: bool,
        ) {
            assert_eq!(
                SPEC.matches_trigger(&TriggerConfig::new(), &chat_event(from_channel)),
                fires
            );
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_source_channel() {
            let stack = SPEC.build_arg_stack(&chat_event(Some(
                serde_json::json!({ "login": "other_chan", "display_name": "OtherChan" }),
            )));
            let (actual, wanted) = published(
                &stack,
                &[
                    ("chat.from_channel.login", text("other_chan")),
                    ("chat.from_channel.display_name", text("OtherChan")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
