use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::{DeliveryLane, Event};
use forge_registry::{
    ChatTriggerFamily, EventRole, FIRST_CHATTERS_ONLY, FormField, TriggerCategory,
    TriggerVariables, admits_chatter, chat_message_condition, first_chatters_only_field,
};
use forge_types::{TriggerConfig, UserText, Variant};

use super::chat_arg_stack::base_chat_variables;

fn default_config() -> TriggerConfig {
    TriggerConfig::from([(FIRST_CHATTERS_ONLY.to_owned(), Variant::Bool(false))])
}

fn config_fields() -> Vec<FormField> {
    vec![first_chatters_only_field()]
}

fn condition_display(config: &TriggerConfig) -> UserText {
    chat_message_condition(config)
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    admits_chatter(config, event)
}

fn variables() -> Option<TriggerVariables> {
    Some(base_chat_variables())
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHAT_MESSAGE,
    category: TriggerCategory::Chat,
    label: "Chat message",
    summary: "Fires for every message posted in chat",
    search_text: "twitch chat message trigger any incoming",
    icon: "message-circle",
    kind: event_kinds::CHANNEL_CHAT_MESSAGE,
    variables,
    matches,
    default_config,
    config_fields,
    condition_display,
    chat_family: Some(ChatTriggerFamily::Message),
    lane: DeliveryLane::Bulk,
    event_role: Some(EventRole::ChatMessage),
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::twitch_event;
    use forge_registry::TriggerKindDescriptor;
    use forge_types::ChatViewer;
    use rstest::rstest;

    mod matching {
        use super::*;

        #[rstest]
        #[case::unfiltered_repeat(false, false, true)]
        #[case::filtered_first(true, true, true)]
        #[case::filtered_repeat(true, false, false)]
        fn first_chatters_filter_admits_only_first_message(
            #[case] first_chatters_only: bool,
            #[case] first_message: bool,
            #[case] fires: bool,
        ) {
            let config = if first_chatters_only {
                TriggerConfig::from([(FIRST_CHATTERS_ONLY.to_owned(), Variant::Bool(true))])
            } else {
                SPEC.default_config()
            };
            let mut event = twitch_event(
                "twitch.channel.chat.message",
                serde_json::json!({ "user": { "login": "bob", "id": "456" }, "message": "hello" }),
            );
            ChatViewer {
                first_message,
                ..ChatViewer::new("42", "viewer")
            }
            .attach(&mut event.payload);
            assert_eq!(SPEC.matches_trigger(&config, &event), fires);
        }
    }
}
