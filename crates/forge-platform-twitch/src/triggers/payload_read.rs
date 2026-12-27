use forge_events::Event;
use forge_registry::{ActorBlock, ActorIdentity, ActorRole, LoginSlot};
use forge_types::{PlatformId, Variant};

use crate::vocabulary::fields::moderation;

pub(super) const fn twitch_actor(role: ActorRole) -> ActorBlock {
    ActorBlock {
        role,
        platform: PlatformId::Twitch,
        login: LoginSlot::Declared,
    }
}

pub(super) fn identity(
    actor: Option<&serde_json::Value>,
    id: &str,
    login: &str,
    display_name: &str,
) -> ActorIdentity {
    ActorIdentity {
        id: actor_text(actor, id),
        display_name: actor_text(actor, display_name),
        login: Some(actor_text(actor, login)),
    }
}

pub(super) fn moderated_user_identity(event: &Event) -> ActorIdentity {
    identity(
        event.payload.get(moderation::USER),
        moderation::USER_ID,
        moderation::USER_LOGIN,
        moderation::USER_DISPLAY_NAME,
    )
}

pub(super) fn acting_moderator_identity(event: &Event) -> ActorIdentity {
    identity(
        event.payload.get(moderation::MODERATOR),
        moderation::MODERATOR_ID,
        moderation::MODERATOR_LOGIN,
        moderation::MODERATOR_DISPLAY_NAME,
    )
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
    actor_text(event.payload.get(object), key)
}

pub(super) fn timestamp(event: &Event, key: &str) -> Option<Variant> {
    crate::timestamp::variant_of(event.payload.get(key))
}

pub(super) fn nested_timestamp(event: &Event, object: &str, key: &str) -> Option<Variant> {
    crate::timestamp::variant_of(event.payload.get(object).and_then(|nested| nested.get(key)))
}

pub(super) fn number(event: &Event, key: &str) -> i64 {
    event
        .payload
        .get(key)
        .and_then(|value| value.as_i64())
        .unwrap_or_default()
}

pub(super) fn nested_number(event: &Event, object: &str, key: &str) -> i64 {
    event
        .payload
        .get(object)
        .and_then(|nested| nested.get(key))
        .and_then(|value| value.as_i64())
        .unwrap_or_default()
}

pub(super) fn nested_flag(event: &Event, object: &str, key: &str) -> bool {
    event
        .payload
        .get(object)
        .and_then(|nested| nested.get(key))
        .and_then(|value| value.as_bool())
        .unwrap_or_default()
}

pub(super) fn text_list(event: &Event, key: &str) -> Variant {
    collect_text(event.payload.get(key))
}

pub(super) fn nested_text_list(event: &Event, object: &str, key: &str) -> Variant {
    collect_text(event.payload.get(object).and_then(|nested| nested.get(key)))
}

pub(super) fn flag(event: &Event, key: &str) -> bool {
    event
        .payload
        .get(key)
        .and_then(|value| value.as_bool())
        .unwrap_or_default()
}

fn collect_text(values: Option<&serde_json::Value>) -> Variant {
    Variant::Array(
        values
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(|item| Variant::String(item.to_owned()))
                    .collect()
            })
            .unwrap_or_default(),
    )
}

fn actor_text(actor: Option<&serde_json::Value>, key: &str) -> String {
    actor
        .and_then(|value| value.get(key))
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{texts, twitch_event};
    use rstest::rstest;

    mod text_list {
        use super::*;

        #[rstest]
        #[case::strings(serde_json::json!(["No spam", "Be kind"]), &["No spam", "Be kind"])]
        #[case::mixed_entries(serde_json::json!(["Keep it civil", 42, { "id": "rule-3" }, "No doxxing"]), &["Keep it civil", "No doxxing"])]
        #[case::not_array(serde_json::json!("No spam"), &[])]
        #[case::null(serde_json::Value::Null, &[])]
        fn keeps_only_string_entries(#[case] wire: serde_json::Value, #[case] expected: &[&str]) {
            let event = twitch_event(
                "twitch.channel.warning.send",
                serde_json::json!({ "rules": wire }),
            );
            assert_eq!(text_list(&event, "rules"), texts(expected));
        }
    }
}
