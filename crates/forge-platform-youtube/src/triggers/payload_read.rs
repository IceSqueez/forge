use forge_events::Event;
use forge_registry::{ActorBlock, ActorIdentity, ActorRole, LoginSlot};
use forge_types::PlatformId;

use crate::vocabulary::fields::chat as chat_fields;
use crate::vocabulary::fields::entity as entity_fields;
use crate::vocabulary::fields::gift as gift_fields;

pub(super) const fn youtube_actor(role: ActorRole) -> ActorBlock {
    ActorBlock {
        role,
        platform: PlatformId::YouTube,
        login: LoginSlot::PlatformHasNone,
    }
}

pub(super) fn identity(entity: Option<&serde_json::Value>) -> ActorIdentity {
    ActorIdentity {
        id: entity_text(entity, entity_fields::CHANNEL_ID),
        display_name: entity_text(entity, entity_fields::DISPLAY_NAME),
        login: None,
    }
}

pub(super) fn author_identity(event: &Event) -> ActorIdentity {
    identity(event.payload.get(chat_fields::AUTHOR))
}

pub(super) fn author_avatar_url(event: &Event) -> Option<String> {
    Some(text(event, chat_fields::AUTHOR_AVATAR_URL)).filter(|url| !url.is_empty())
}

pub(super) fn gifter_identity(event: &Event) -> ActorIdentity {
    identity(event.payload.get(gift_fields::GIFTER))
}

pub(super) fn text(event: &Event, key: &str) -> String {
    event
        .payload
        .get(key)
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn nested_text(event: &Event, object: &str, key: &str) -> String {
    entity_text(event.payload.get(object), key)
}

pub(super) fn number(event: &Event, key: &str) -> i64 {
    event
        .payload
        .get(key)
        .and_then(|value| value.as_i64())
        .unwrap_or_default()
}

fn entity_text(entity: Option<&serde_json::Value>, key: &str) -> String {
    entity
        .and_then(|value| value.get(key))
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use forge_events::EventSource;
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn event(payload: serde_json::Value) -> Event {
        Event::new(EventSource::YouTube, "youtube.chat.message", payload)
    }

    mod text {
        use super::*;

        #[rstest]
        #[case::missing(json!({}))]
        #[case::null(json!({ "message_text": null }))]
        #[case::number(json!({ "message_text": 7 }))]
        #[case::array(json!({ "message_text": ["hello"] }))]
        #[case::object(json!({ "message_text": { "text": "hello" } }))]
        fn returns_empty_when_field_is_missing_or_not_string(#[case] payload: serde_json::Value) {
            assert_eq!(text(&event(payload), "message_text"), String::new());
        }
    }

    mod number {
        use super::*;

        #[rstest]
        #[case::missing(json!({}))]
        #[case::null(json!({ "count": null }))]
        #[case::string(json!({ "count": "5" }))]
        #[case::float(json!({ "count": 5.5 }))]
        fn returns_zero_when_field_is_missing_or_not_integer(#[case] payload: serde_json::Value) {
            assert_eq!(number(&event(payload), "count"), 0);
        }

        #[test]
        fn reads_negative_integer() {
            assert_eq!(number(&event(json!({ "count": -3 })), "count"), -3);
        }
    }

    mod nested_text {
        use super::*;

        #[test]
        fn reads_field_inside_object() {
            assert_eq!(
                nested_text(
                    &event(json!({ "title": { "new": "Live" } })),
                    "title",
                    "new"
                ),
                "Live"
            );
        }

        #[rstest]
        #[case::missing(json!({}))]
        #[case::string_parent(json!({ "title": "Live" }))]
        #[case::number_parent(json!({ "title": 7 }))]
        fn returns_empty_when_parent_is_missing_or_not_object(#[case] payload: serde_json::Value) {
            assert_eq!(nested_text(&event(payload), "title", "new"), String::new());
        }
    }

    mod identity {
        use super::*;

        #[test]
        fn reads_channel_id_and_display_name_without_login() {
            let full = identity(Some(&json!({
                "channel_id": "UCxyz",
                "display_name": "Viewer One",
            })));
            assert_eq!(
                full,
                ActorIdentity {
                    id: "UCxyz".to_owned(),
                    display_name: "Viewer One".to_owned(),
                    login: None,
                }
            );
        }

        #[rstest]
        #[case::none(None)]
        #[case::empty(Some(json!({})))]
        #[case::null_fields(Some(json!({ "channel_id": null, "display_name": null })))]
        fn is_empty_when_entity_is_missing_or_null(#[case] entity: Option<serde_json::Value>) {
            assert_eq!(
                identity(entity.as_ref()),
                ActorIdentity {
                    id: String::new(),
                    display_name: String::new(),
                    login: None,
                }
            );
        }
    }
}
