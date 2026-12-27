use std::collections::BTreeMap;

use forge_events::Event;
use forge_types::{ArgStack, ChatPayload, ChatSegment, DeclaredVariable, Variant, VariantKind};

pub(crate) const MESSAGE_EMOTES_VARIABLE: &str = "message_emotes";
pub(crate) const MESSAGE_EMOTE_IDS_VARIABLE: &str = "message_emote_ids";

pub(crate) fn message_emotes_declaration() -> DeclaredVariable {
    DeclaredVariable {
        name: MESSAGE_EMOTES_VARIABLE.to_owned(),
        kind: VariantKind::Array,
        synthesis: None,
    }
}

pub fn chat_emote_codes(event: &Event) -> Vec<String> {
    let Some(envelope) = event.payload.get(ChatPayload::KEY) else {
        return Vec::new();
    };
    let Ok(chat) = serde_json::from_value::<ChatPayload>(envelope.clone()) else {
        return Vec::new();
    };
    chat.segments
        .into_iter()
        .filter_map(|segment| match segment {
            ChatSegment::Emote { name, .. } if !name.trim().is_empty() => Some(name),
            _ => None,
        })
        .collect()
}

pub fn message_emote_codes(args: &ArgStack) -> Vec<String> {
    args.get(MESSAGE_EMOTES_VARIABLE)
        .and_then(Variant::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Variant::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn message_emote_ids_declaration() -> DeclaredVariable {
    DeclaredVariable {
        name: MESSAGE_EMOTE_IDS_VARIABLE.to_owned(),
        kind: VariantKind::Object,
        synthesis: None,
    }
}

fn is_cheer(id: &str, name: &str) -> bool {
    name.get(..id.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(id))
        .and_then(|_| name.get(id.len()..))
        .is_some_and(|amount| !amount.is_empty() && amount.chars().all(|c| c.is_ascii_digit()))
}

pub(crate) fn chat_emote_ids(event: &Event) -> BTreeMap<String, String> {
    let Some(envelope) = event.payload.get(ChatPayload::KEY) else {
        return BTreeMap::new();
    };
    let Ok(chat) = serde_json::from_value::<ChatPayload>(envelope.clone()) else {
        return BTreeMap::new();
    };
    chat.segments
        .into_iter()
        .filter_map(|segment| match segment {
            ChatSegment::Emote { id, name }
                if !id.trim().is_empty() && !name.trim().is_empty() && !is_cheer(&id, &name) =>
            {
                Some((name, id))
            }
            _ => None,
        })
        .collect()
}

pub fn message_emote_ids(args: &ArgStack) -> BTreeMap<String, String> {
    args.get(MESSAGE_EMOTE_IDS_VARIABLE)
        .and_then(Variant::as_object)
        .map(|ids| {
            ids.iter()
                .filter_map(|(name, id)| Some((name.clone(), id.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use forge_events::EventSource;
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn chat_event(chat: serde_json::Value) -> Event {
        Event::new(
            EventSource::Twitch,
            "twitch.channel.chat.message",
            json!({ ChatPayload::KEY: chat }),
        )
    }

    fn chat_with(segments: serde_json::Value) -> serde_json::Value {
        json!({
            "platform_msg_id": "m-1",
            "author": "NovaFox",
            "author_color": null,
            "segments": segments,
            "badges": [],
            "is_event": false,
            "event_detail": null,
        })
    }

    fn stack_with(name: &str, value: Option<Variant>) -> ArgStack {
        match value {
            Some(value) => ArgStack::new().set(name.to_owned(), value),
            None => ArgStack::new(),
        }
    }

    fn string(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    mod chat_emote_codes {
        use super::*;

        #[test]
        fn keeps_only_named_emote_segments_in_message_order() {
            let event = chat_event(chat_with(json!([
                { "type": "emote", "id": "425618", "name": "LUL" },
                { "type": "text", "text": " that was " },
                { "type": "mention", "username": "aurora" },
                { "type": "emote", "id": "Cheer", "name": "Cheer100" },
                { "type": "emote", "id": "1", "name": "" },
                { "type": "emote", "id": "2", "name": "   " },
                { "type": "emote", "id": "425618", "name": "LUL" },
            ])));

            assert_eq!(chat_emote_codes(&event), ["LUL", "Cheer100", "LUL"]);
        }

        #[rstest]
        #[case::no_envelope(json!({ "message": "LUL" }))]
        #[case::envelope_not_object(json!({ ChatPayload::KEY: "LUL" }))]
        #[case::envelope_without_segments(
            json!({ ChatPayload::KEY: { "platform_msg_id": "m-1", "author": "NovaFox" } })
        )]
        #[case::no_segments(json!({ ChatPayload::KEY: chat_with(json!([])) }))]
        fn are_empty_for_absent_or_unreadable_chat_envelope(#[case] payload: serde_json::Value) {
            let event = Event::new(EventSource::Twitch, "twitch.channel.chat.message", payload);

            assert!(chat_emote_codes(&event).is_empty());
        }
    }

    mod chat_emote_ids {
        use super::*;

        #[test]
        fn map_each_native_emote_name_to_its_id() {
            let event = chat_event(chat_with(json!([
                { "type": "emote", "id": "425618", "name": "LUL" },
                { "type": "text", "text": " and " },
                { "type": "emote", "id": "emotesv2_dcd06b30a5c24f6eb871e8f5edbd44f7", "name": "DinoDance" },
            ])));

            assert_eq!(
                chat_emote_ids(&event),
                BTreeMap::from([
                    (
                        "DinoDance".to_owned(),
                        "emotesv2_dcd06b30a5c24f6eb871e8f5edbd44f7".to_owned()
                    ),
                    ("LUL".to_owned(), "425618".to_owned()),
                ])
            );
        }

        #[rstest]
        #[case::capitalized_prefix(json!({ "type": "emote", "id": "Cheer", "name": "Cheer100" }))]
        #[case::lowercase_prefix(json!({ "type": "emote", "id": "cheer", "name": "Cheer500" }))]
        fn skip_cheermotes(#[case] segment: serde_json::Value) {
            let event = chat_event(chat_with(json!([segment])));

            assert!(chat_emote_ids(&event).is_empty());
        }

        #[rstest]
        #[case::blank_id(json!({ "type": "emote", "id": "", "name": "Blank" }))]
        #[case::blank_name(json!({ "type": "emote", "id": "3", "name": "  " }))]
        fn skip_emote_with_blank_id_or_name(#[case] segment: serde_json::Value) {
            let event = chat_event(chat_with(json!([segment])));

            assert!(chat_emote_ids(&event).is_empty());
        }

        #[test]
        fn keep_emote_named_after_its_id_without_bit_amount() {
            let event = chat_event(chat_with(json!([
                { "type": "emote", "id": "Kappa", "name": "Kappa" },
                { "type": "emote", "id": "Cheer", "name": "CheerHype" },
            ])));

            assert_eq!(
                chat_emote_ids(&event).into_keys().collect::<Vec<_>>(),
                ["CheerHype", "Kappa"]
            );
        }
    }

    mod message_emote_ids {
        use super::*;

        #[test]
        fn read_only_string_ids_of_variable() {
            let mixed = Variant::Object(BTreeMap::from([
                ("LUL".to_owned(), string("425618")),
                ("Kappa".to_owned(), Variant::Int(25)),
            ]));

            assert_eq!(
                message_emote_ids(&stack_with(MESSAGE_EMOTE_IDS_VARIABLE, Some(mixed))),
                BTreeMap::from([("LUL".to_owned(), "425618".to_owned())])
            );
        }

        #[rstest]
        #[case::not_object(Some(string("LUL")))]
        #[case::missing(None)]
        fn are_empty_when_variable_is_not_object(#[case] value: Option<Variant>) {
            assert!(message_emote_ids(&stack_with(MESSAGE_EMOTE_IDS_VARIABLE, value)).is_empty());
        }
    }

    mod message_emote_codes {
        use super::*;

        #[rstest]
        #[case::all_strings(vec![string("LUL"), string("Kappa")], vec!["LUL", "Kappa"])]
        #[case::mixed_item_types(
            vec![
                Variant::Int(7),
                string("LUL"),
                Variant::Bool(true),
                Variant::Array(vec![string("Kappa")]),
            ],
            vec!["LUL"]
        )]
        fn read_string_items_of_variable(#[case] items: Vec<Variant>, #[case] expected: Vec<&str>) {
            assert_eq!(
                message_emote_codes(&stack_with(
                    MESSAGE_EMOTES_VARIABLE,
                    Some(Variant::Array(items))
                )),
                expected
            );
        }

        #[rstest]
        #[case::not_array(Some(string("LUL")))]
        #[case::missing(None)]
        fn are_empty_when_variable_is_not_array(#[case] value: Option<Variant>) {
            assert!(message_emote_codes(&stack_with(MESSAGE_EMOTES_VARIABLE, value)).is_empty());
        }
    }
}
