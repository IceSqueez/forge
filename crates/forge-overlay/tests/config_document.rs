#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{ALERT_KIND, BLOB_IDENTITY, PAGE_CREDENTIAL, registry};

use forge_overlay::config::{
    BORDER_COLOR, DEFAULT_ICON, DESIGN_HEIGHT, DESIGN_WIDTH, DURATION, FONT, ICON, MARGIN_BOTTOM,
    MARGIN_LEFT, MARGIN_RIGHT, MARGIN_TOP, SOUND, TEXT_COLOR, TEXT_SIZE,
};
use forge_overlay::motion::{
    ENTRANCE, ENTRANCE_MS, EXIT, EXIT_MS, INTENSITY, TEXT_EFFECT, TEXT_STAGGER_CUSTOM, TEXT_UNIT,
};
use forge_overlay::{
    GENERATED_MEDIA_DIRECTORY, ICON_FILE_FIELD, ICON_TINTABLE_FIELD, OverlayConfig,
    OverlayInstance, OverlayKindRegistry, OverlayMedia, ResolvedMedia, SampleContext,
    config_document, register_builtin_kinds,
};
use forge_types::Variant;
use rstest::rstest;
use serde_json::{Value, json};

const SVG: &str = "svg";

fn raw_document(config: OverlayConfig, credential: Option<&str>, media: OverlayMedia) -> String {
    let mut reg = OverlayKindRegistry::new();
    register_builtin_kinds(&mut reg).expect("the builtin overlay kinds register");
    let descriptor = reg
        .get(ALERT_KIND)
        .expect("the alert kind ships in this build");
    let instance = OverlayInstance {
        id: "sub-alert-1".to_owned(),
        display_name: "Sub alert".to_owned(),
        kind_id: ALERT_KIND.to_owned(),
        config,
        source_overrides: Vec::new(),
        credential: credential.map(forge_types::OverlayCredential::new),
        media,
        sample: SampleContext::neutral(),
    };

    config_document(&instance, descriptor).expect("the config document builds")
}

fn document(config: OverlayConfig) -> Value {
    serde_json::from_str(&raw_document(config, None, OverlayMedia::default()))
        .expect("the config document is valid JSON")
}

fn document_with_media(config: OverlayConfig, media: OverlayMedia) -> Value {
    serde_json::from_str(&raw_document(config, None, media))
        .expect("the config document is valid JSON")
}

fn icon_config(stored: &str) -> OverlayConfig {
    OverlayConfig::from([(ICON.to_owned(), Variant::String(stored.to_owned()))])
}

const NEWER_BUILD_KEY: &str = "legacy_sound_path";

fn bound_document() -> Value {
    serde_json::from_str(&raw_document(
        OverlayConfig::new(),
        Some(PAGE_CREDENTIAL),
        OverlayMedia::default(),
    ))
    .expect("the config document is valid JSON")
}

#[test]
fn envelope_uses_camel_case_field_names() {
    let doc = document(OverlayConfig::new());

    let mut keys: Vec<&str> = doc
        .as_object()
        .expect("the document is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();

    assert_eq!(
        keys,
        [
            "config",
            "configSchemaVersion",
            "displayName",
            "documentVersion",
            "generatorVersion",
            "kindId",
            "overlayId",
        ]
    );
}

#[test]
fn carries_config_keys_verbatim() {
    let doc = document(OverlayConfig::from([(
        NEWER_BUILD_KEY.to_owned(),
        Variant::String("fanfare.mp3".to_owned()),
    )]));
    let config = doc["config"].as_object().expect("config is an object");

    for key in [
        TEXT_COLOR,
        BORDER_COLOR,
        FONT,
        ENTRANCE,
        ENTRANCE_MS,
        TEXT_EFFECT,
        TEXT_UNIT,
        TEXT_STAGGER_CUSTOM,
        EXIT,
        EXIT_MS,
        INTENSITY,
        DURATION,
        SOUND,
        TEXT_SIZE,
        DESIGN_WIDTH,
        DESIGN_HEIGHT,
        MARGIN_TOP,
        MARGIN_RIGHT,
        MARGIN_BOTTOM,
        MARGIN_LEFT,
        NEWER_BUILD_KEY,
    ] {
        assert!(config.contains_key(key), "{key}");
    }
}

#[test]
fn keeps_config_keys_out_of_camel_case_rename() {
    let doc = document(OverlayConfig::from([(
        NEWER_BUILD_KEY.to_owned(),
        Variant::String("fanfare.mp3".to_owned()),
    )]));

    assert!(doc["config"].get("legacySoundPath").is_none());
}

#[rstest]
#[case::int_duration(DURATION, Value::is_i64)]
#[case::string_font(FONT, Value::is_string)]
#[case::bool_vendor_key("vendor.enabled", Value::is_boolean)]
fn serializes_values_as_plain_json(#[case] key: &str, #[case] is_plain: fn(&Value) -> bool) {
    let doc = document(OverlayConfig::from([(
        "vendor.enabled".to_owned(),
        Variant::Bool(true),
    )]));

    assert!(is_plain(&doc["config"][key]), "{:?}", doc["config"][key]);
}

#[test]
fn icon_serializes_as_file_and_tintable() {
    let media = OverlayMedia {
        resolved: vec![
            ResolvedMedia::new(ICON, BLOB_IDENTITY, SVG, b"<svg/>".to_vec())
                .expect("a content id is a token"),
        ],
        issues: Vec::new(),
    };
    let path = format!("{GENERATED_MEDIA_DIRECTORY}/{BLOB_IDENTITY}.{SVG}");

    let doc = document_with_media(icon_config(DEFAULT_ICON), media);

    assert_eq!(
        doc["config"][ICON],
        json!({ ICON_FILE_FIELD: path, ICON_TINTABLE_FIELD: true })
    );
}

mod credential {
    use super::*;

    #[test]
    fn is_top_level_when_bound() {
        assert_eq!(
            bound_document()["credential"].as_str(),
            Some(PAGE_CREDENTIAL)
        );
    }

    #[test]
    fn stays_out_of_config_map() {
        assert!(
            !bound_document()["config"]
                .to_string()
                .contains(PAGE_CREDENTIAL)
        );
    }

    #[test]
    fn slot_absent_when_unbound() {
        assert!(document(OverlayConfig::new()).get("credential").is_none());
    }
}

#[test]
fn omits_delivered_keys_for_every_kind() {
    let reg = registry();
    for descriptor in reg.all() {
        let instance = OverlayInstance {
            id: "probe-1".to_owned(),
            display_name: "Probe".to_owned(),
            kind_id: descriptor.id().to_owned(),
            config: OverlayConfig::new(),
            source_overrides: Vec::new(),
            credential: None,
            media: OverlayMedia::default(),
            sample: SampleContext::neutral(),
        };
        let doc: Value = serde_json::from_str(
            &config_document(&instance, descriptor).expect("the config document builds"),
        )
        .expect("the config document is valid JSON");
        let config = doc["config"].as_object().expect("config is an object");

        for sectioned in descriptor.config_fields().iter().filter(|s| s.delivered) {
            assert!(
                !config.contains_key(sectioned.field.key()),
                "{} sends delivered key '{}'",
                descriptor.id(),
                sectioned.field.key()
            );
        }
    }
}
