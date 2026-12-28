#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{
    ALERT_KIND, BLANK_KIND, CARD_KIND, CHAT_KIND, FRAME_KIND, GOAL_KIND, IDENTITY, LATEST_KIND,
    PAGE_CREDENTIAL, TICKER_KIND, registry, sub_alert_instance,
};

use std::collections::BTreeMap;

use forge_overlay::config::{
    AUTHOR, AUTHOR_COLOR, AVATAR, BADGES, EVENT, HEADLINE, LABEL, MESSAGE, MESSAGE_ID, PLATFORM,
    SUBLINE, TARGET, USER_ID, VALUE,
};
use forge_overlay::{OverlayInstance, sample_document};
use serde_json::Value;

fn raw_sample(kind_id: &str, credential: Option<&str>) -> String {
    let reg = registry();
    let descriptor = reg.get(kind_id).expect("a registered builtin kind");
    let instance = OverlayInstance {
        credential: credential.map(forge_types::OverlayCredential::new),
        ..sub_alert_instance(kind_id)
    };

    sample_document(&instance, descriptor).expect("the sample document builds")
}

fn sample(kind_id: &str) -> Value {
    serde_json::from_str(&raw_sample(kind_id, None)).expect("the sample document is valid JSON")
}

fn content_of(document: &Value) -> &serde_json::Map<String, Value> {
    document["content"]
        .as_object()
        .expect("the preview page reads content as an object")
}

fn content_text(kind_id: &str) -> BTreeMap<String, String> {
    content_of(&sample(kind_id))
        .iter()
        .map(|(key, value)| {
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            (key.clone(), text)
        })
        .collect()
}

fn expected_content(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn mentions(value: &Value, name: &str) -> bool {
    match value {
        Value::Object(fields) => {
            fields.contains_key(name) || fields.values().any(|held| mentions(held, name))
        }
        Value::Array(items) => items.iter().any(|held| mentions(held, name)),
        _ => false,
    }
}

fn carries_tagged_variant(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            (fields.contains_key("type") && fields.contains_key("value"))
                || fields.values().any(carries_tagged_variant)
        }
        Value::Array(items) => items.iter().any(carries_tagged_variant),
        _ => false,
    }
}

#[test]
fn envelope_fields() {
    for kind_id in [
        ALERT_KIND,
        BLANK_KIND,
        CARD_KIND,
        CHAT_KIND,
        FRAME_KIND,
        GOAL_KIND,
        LATEST_KIND,
        TICKER_KIND,
    ] {
        let document = sample(kind_id);
        let mut keys: Vec<&str> = document
            .as_object()
            .expect("the sample document is an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();

        assert_eq!(
            keys,
            [
                "content",
                "documentVersion",
                "generatorVersion",
                "kindId",
                "overlayId",
            ]
        );
    }
}

#[test]
fn envelope_names_overlay_and_kind() {
    for kind_id in [ALERT_KIND, CHAT_KIND, GOAL_KIND] {
        let document = sample(kind_id);

        assert_eq!(
            (document["overlayId"].as_str(), document["kindId"].as_str()),
            (Some(IDENTITY), Some(kind_id))
        );
    }
}

#[test]
fn omits_credential() {
    for kind_id in [
        ALERT_KIND,
        BLANK_KIND,
        CARD_KIND,
        CHAT_KIND,
        FRAME_KIND,
        GOAL_KIND,
        LATEST_KIND,
        TICKER_KIND,
    ] {
        let raw = raw_sample(kind_id, Some(PAGE_CREDENTIAL));
        let document: Value =
            serde_json::from_str(&raw).expect("the sample document is valid JSON");

        assert_eq!(
            (
                raw.contains(PAGE_CREDENTIAL),
                mentions(&document, "credential")
            ),
            (false, false)
        );
    }
}

#[test]
fn visual_kind_samples_content() {
    for descriptor in registry().all().filter(|d| d.has_visual_page()) {
        assert!(
            !content_of(&sample(descriptor.id())).is_empty(),
            "{}",
            descriptor.id()
        );
    }
}

#[test]
fn content_values_are_plain_scalars() {
    for kind_id in [
        ALERT_KIND,
        BLANK_KIND,
        CARD_KIND,
        CHAT_KIND,
        FRAME_KIND,
        GOAL_KIND,
        LATEST_KIND,
        TICKER_KIND,
    ] {
        let document = sample(kind_id);

        assert!(!carries_tagged_variant(&document["content"]));
        for (key, value) in content_of(&document) {
            assert!(
                value.is_string() || value.is_number() || value.is_boolean(),
                "{key} as {value}"
            );
        }
    }
}

#[test]
fn content_per_kind() {
    let cases: [(&str, &[(&str, &str)]); 8] = [
        (
            ALERT_KIND,
            &[
                (HEADLINE, "Thanks for the sub!"),
                (SUBLINE, "61 months subscribed"),
            ],
        ),
        (BLANK_KIND, &[]),
        (
            CARD_KIND,
            &[
                (HEADLINE, "Welcome to the stream"),
                (SUBLINE, "Say hi in chat"),
            ],
        ),
        (
            CHAT_KIND,
            &[
                (AUTHOR, "~testuser"),
                (AUTHOR_COLOR, "#89dceb"),
                (AVATAR, ""),
                (BADGES, ""),
                (EVENT, ""),
                (MESSAGE, "hey, great stream!"),
                (MESSAGE_ID, "messageid_sample"),
                (PLATFORM, ""),
                (USER_ID, "sample-user-1"),
            ],
        ),
        (FRAME_KIND, &[(HEADLINE, ""), (SUBLINE, "LIVE")]),
        (GOAL_KIND, &[(LABEL, ""), (TARGET, "100"), (VALUE, "0")]),
        (
            LATEST_KIND,
            &[
                (HEADLINE, "PixelPal"),
                (LABEL, "Last donation"),
                (SUBLINE, "\u{20b4}100"),
            ],
        ),
        (
            TICKER_KIND,
            &[
                (HEADLINE, "Latest cheer: 5001 bits"),
                (SUBLINE, "\"hey, great stream!\""),
            ],
        ),
    ];
    for (kind_id, pairs) in cases {
        assert_eq!(content_text(kind_id), expected_content(pairs));
    }
}
