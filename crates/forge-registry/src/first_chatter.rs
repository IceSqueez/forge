use forge_events::Event;
use forge_types::{ChatViewer, DeclaredVariable, TriggerConfig, UserText, Variant, VariantKind};

use crate::condition_messages::{any_condition, first_time_chatters_condition};
use crate::form::FormField;

pub const FIRST_CHATTERS_ONLY: &str = "first_chatters_only";
pub(crate) const FIRST_MESSAGE_VARIABLE: &str = "first_message";

pub fn first_chatters_only_field() -> FormField {
    FormField::Toggle {
        key: FIRST_CHATTERS_ONLY,
        label: "Only first-time chatters",
    }
}

pub(crate) fn first_message_declaration() -> DeclaredVariable {
    DeclaredVariable {
        name: FIRST_MESSAGE_VARIABLE.to_owned(),
        kind: VariantKind::Bool,
        synthesis: None,
    }
}

pub(crate) fn is_first_chat_message(event: &Event) -> bool {
    ChatViewer::read(&event.payload).is_some_and(|viewer| viewer.first_message)
}

pub(crate) fn first_chatters_only(config: &TriggerConfig) -> bool {
    config
        .get(FIRST_CHATTERS_ONLY)
        .and_then(Variant::as_bool)
        .unwrap_or(false)
}

pub fn admits_chatter(config: &TriggerConfig, event: &Event) -> bool {
    !first_chatters_only(config) || is_first_chat_message(event)
}

pub fn chat_message_condition(config: &TriggerConfig) -> UserText {
    if first_chatters_only(config) {
        first_time_chatters_condition()
    } else {
        any_condition()
    }
}

#[cfg(test)]
mod tests {
    use forge_events::EventSource;
    use rstest::rstest;

    use super::*;

    fn chat_line(envelope: Option<bool>) -> Event {
        let mut payload = serde_json::json!({ "message": "hi" });
        if let Some(first_message) = envelope {
            ChatViewer {
                first_message,
                ..ChatViewer::new("42", "viewer")
            }
            .attach(&mut payload);
        }
        Event::new(EventSource::Twitch, "twitch.channel.chat.message", payload)
    }

    fn filter(value: Option<Variant>) -> TriggerConfig {
        value
            .map(|v| TriggerConfig::from([(FIRST_CHATTERS_ONLY.to_owned(), v)]))
            .unwrap_or_default()
    }

    mod admits_chatter {
        use super::*;

        #[rstest]
        #[case::unset_repeat_chatter(None, Some(false))]
        #[case::unset_without_envelope(None, None)]
        #[case::off_repeat_chatter(Some(Variant::Bool(false)), Some(false))]
        #[case::off_first_chatter(Some(Variant::Bool(false)), Some(true))]
        #[case::non_bool_value(Some(Variant::String("true".to_owned())), Some(false))]
        fn admits_every_chatter_when_filter_is_not_on(
            #[case] value: Option<Variant>,
            #[case] envelope: Option<bool>,
        ) {
            assert!(admits_chatter(&filter(value), &chat_line(envelope)));
        }

        #[test]
        fn admits_first_message_when_filter_is_on() {
            assert!(admits_chatter(
                &filter(Some(Variant::Bool(true))),
                &chat_line(Some(true))
            ));
        }

        #[rstest]
        #[case::repeat_chatter(Some(false))]
        #[case::without_envelope(None)]
        fn rejects_line_not_known_as_first_message_when_filter_is_on(
            #[case] envelope: Option<bool>,
        ) {
            assert!(!admits_chatter(
                &filter(Some(Variant::Bool(true))),
                &chat_line(envelope)
            ));
        }
    }

    mod chat_message_condition {
        use super::*;

        #[test]
        fn reads_first_time_chatters_when_filter_is_on() {
            assert_eq!(
                chat_message_condition(&filter(Some(Variant::Bool(true)))),
                first_time_chatters_condition()
            );
        }

        #[rstest]
        #[case::off(Some(Variant::Bool(false)))]
        #[case::unset(None)]
        fn reads_any_when_filter_is_not_on(#[case] value: Option<Variant>) {
            assert_eq!(chat_message_condition(&filter(value)), any_condition());
        }
    }
}
