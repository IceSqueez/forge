#![expect(clippy::panic, reason = "test fixtures assert directly")]
use crate::common;
use crate::common::registry;

use std::collections::BTreeSet;

use rstest::rstest;

use forge_overlay::config::{
    ACCENT_GREEN, ACCENT_GREEN_HEX, ACCENT_MAUVE, ACCENT_MAUVE_HEX, ACCENT_OPTIONS, ACCENT_PEACH,
    ACCENT_PEACH_HEX, ACCENT_RED, ACCENT_RED_HEX, ACCENT_SKY, ACCENT_SKY_HEX, ACCENT_YELLOW,
    ACCENT_YELLOW_HEX, MARGIN_BOTTOM, MARGIN_LEFT, MARGIN_RIGHT, MARGIN_TOP, TEXT_SIZE,
};
use forge_overlay::metrics::{
    MARGIN_BOTTOM_PROPERTY, MARGIN_LEFT_PROPERTY, MARGIN_RIGHT_PROPERTY, MARGIN_TOP_PROPERTY,
    TEXT_SCALE_PROPERTY, TEXT_SIZE_PROPERTY,
};
use forge_overlay::{
    MOTION_ASSET, MOTION_SOURCE, PREVIEW_CONNECTION_FIELD, PREVIEW_PARAM, PREVIEW_VALUE,
    RUNTIME_SOURCE, SAMPLE_FILE,
};

fn function_body(name: &str) -> &'static str {
    common::js_function(RUNTIME_SOURCE, name)
}

fn at(body: &str, needle: &str) -> usize {
    body.find(needle)
        .unwrap_or_else(|| panic!("the runtime no longer contains '{needle}'"))
}

fn behind_the_preview_gate(body: &str, needle: &str) -> bool {
    let gate = at(body, "if (!previewing)");
    at(body, needle) > at(&body[gate..], "return;") + gate
}

fn members_called_on(source: &str, receiver: &str) -> BTreeSet<String> {
    source
        .match_indices(receiver)
        .map(|(at, _)| {
            source[at + receiver.len()..]
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect()
        })
        .filter(|member: &String| !member.is_empty())
        .collect()
}

#[test]
fn maps_every_offered_accent() {
    let offered: BTreeSet<String> = ACCENT_OPTIONS
        .iter()
        .map(|name| (*name).to_owned())
        .collect();

    assert_eq!(
        common::js_object_keys(RUNTIME_SOURCE, "var ACCENT_HEX = {"),
        offered
    );
}

#[test]
fn accent_hex_matches_form() {
    let cases: [(&str, &str); 6] = [
        (ACCENT_MAUVE, ACCENT_MAUVE_HEX),
        (ACCENT_SKY, ACCENT_SKY_HEX),
        (ACCENT_GREEN, ACCENT_GREEN_HEX),
        (ACCENT_PEACH, ACCENT_PEACH_HEX),
        (ACCENT_YELLOW, ACCENT_YELLOW_HEX),
        (ACCENT_RED, ACCENT_RED_HEX),
    ];
    for (name, hex) in cases {
        assert!(
            common::js_block(RUNTIME_SOURCE, "var ACCENT_HEX = {")
                .contains(&format!("{name}: \"{hex}\""))
        );
    }
}

#[test]
fn publishes_every_helper_pages_call() {
    let published = common::js_object_keys(RUNTIME_SOURCE, "window.forge = Object.freeze({");

    for descriptor in registry().all() {
        for called in members_called_on(descriptor.page_assets().behavior, "forge.") {
            assert!(
                published.contains(&called),
                "{} calls forge.{called}",
                descriptor.id()
            );
        }
    }
}

#[test]
fn declares_constant() {
    let cases: [String; 8] = [
        format!("var PREVIEW_PARAM = \"{PREVIEW_PARAM}\";"),
        format!("var PREVIEW_VALUE = \"{PREVIEW_VALUE}\";"),
        format!("var PREVIEW_CONNECTION_FIELD = \"{PREVIEW_CONNECTION_FIELD}\";"),
        format!("var SAMPLE_FILE = \"./{SAMPLE_FILE}\";"),
        format!("var MOTION_ASSET = \"{MOTION_ASSET}\";"),
        format!("var TEXT_SIZE_PROPERTY = \"{TEXT_SIZE_PROPERTY}\";"),
        "var PIXEL_UNIT = \"px\";".to_owned(),
        "var NO_UNIT = \"\";".to_owned(),
    ];
    for declaration in cases {
        assert!(RUNTIME_SOURCE.contains(&declaration));
    }
}

#[test]
fn identify_frame_carries_preview_flag() {
    assert!(function_body("identify").contains("frame[PREVIEW_CONNECTION_FIELD] = previewing;"));
}

#[test]
fn never_publishes_text_scale_property() {
    assert!(!RUNTIME_SOURCE.contains(&format!("\"{TEXT_SCALE_PROPERTY}\"")));
}

#[test]
fn applies_text_size_unitless() {
    assert!(RUNTIME_SOURCE.contains(&format!(
        "applySize(TEXT_SIZE_PROPERTY, values.{TEXT_SIZE}, NO_UNIT);"
    )));
}

#[rstest]
#[case::publishes_only_positive("value > 0")]
#[case::removes_left_out_size("removeProperty(property)")]
fn apply_size_handles_non_positive(#[case] needle: &str) {
    assert!(function_body("applySize").contains(needle));
}

#[test]
fn loads_sample_only_when_previewing() {
    assert!(behind_the_preview_gate(
        function_body("start"),
        "loadSample("
    ));
}

#[test]
fn paints_checkerboard_from_one_place() {
    assert_eq!(RUNTIME_SOURCE.matches("paintCheckerboard();").count(), 1);
}

#[test]
fn paints_checkerboard_only_when_previewing() {
    assert!(behind_the_preview_gate(
        function_body("start"),
        "paintCheckerboard();"
    ));
}

#[test]
fn replay_gated_on_previewing() {
    let replay = function_body("replayPreview");

    assert!(at(replay, "if (!previewing") < at(replay, "window.setTimeout("));
}

#[test]
fn show_replays_after_conceal() {
    assert!(function_body("show").contains("conceal(nodes, replayPreview)"));
}

#[test]
fn no_look_calls_sound() {
    for descriptor in registry().all() {
        assert!(
            !members_called_on(descriptor.page_assets().behavior, "forge.").contains("sound"),
            "{}",
            descriptor.id()
        );
    }
}

#[test]
fn maps_margin_side() {
    let cases: [(&str, &str, bool); 4] = [
        (MARGIN_TOP, MARGIN_TOP_PROPERTY, true),
        (MARGIN_RIGHT, MARGIN_RIGHT_PROPERTY, false),
        (MARGIN_BOTTOM, MARGIN_BOTTOM_PROPERTY, true),
        (MARGIN_LEFT, MARGIN_LEFT_PROPERTY, false),
    ];
    for (key, property, vertical) in cases {
        assert!(RUNTIME_SOURCE.contains(&format!(
            "{{ key: \"{key}\", property: \"{property}\", vertical: {vertical} }}"
        )));
    }
}

#[test]
fn declares_frame_name() {
    let cases: [(&str, &str); 5] = [
        ("CONTENT_FRAME", forge_overlay::CONTENT_FRAME),
        ("RELOAD_FRAME", forge_overlay::RELOAD_FRAME),
        ("CLEAR_FRAME", forge_overlay::CLEAR_FRAME),
        ("REMOVE_FRAME", forge_overlay::REMOVE_FRAME),
        ("AVATAR_FRAME", forge_overlay::AVATAR_FRAME),
    ];
    for (variable, pushed) in cases {
        assert!(RUNTIME_SOURCE.contains(&format!("var {variable} = \"{pushed}\";")));
    }
}

#[test]
fn fill_avatars_reads_every_frame_field() {
    let frame = forge_overlay::RowAvatar {
        slot: forge_overlay::ChatAvatarSlot {
            platform: forge_types::PlatformId::Twitch,
            user_id: "42".to_owned(),
        },
        url: "https://static-cdn.jtvnw.net/a.png".to_owned(),
    }
    .frame();
    let reader = function_body("fillAvatars");
    let fields = frame.as_object().expect("an avatar frame is a JSON object");

    for name in fields.keys().filter(|name| name.as_str() != "frame") {
        assert!(reader.contains(&format!("frame.{name}")), "{name}");
    }
}

#[test]
fn calls_only_published_motion_functions() {
    let published = common::js_object_keys(MOTION_SOURCE, "window.forgeMotion = Object.freeze({");
    let called = members_called_on(RUNTIME_SOURCE, "engine.");

    let missing: BTreeSet<_> = called.difference(&published).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[rstest]
#[case::document_visibility(
    "VISIBILITY_EVENT",
    "visibilitychange",
    "document_.addEventListener(VISIBILITY_EVENT, seenChanged);"
)]
#[case::obs_source_visible(
    "SOURCE_VISIBLE_EVENT",
    "obsSourceVisibleChanged",
    "window.addEventListener(SOURCE_VISIBLE_EVENT, sourceVisibilityChanged);"
)]
fn subscribes_to_visibility_event(
    #[case] variable: &str,
    #[case] event: &str,
    #[case] subscription: &str,
) {
    assert_eq!(
        (
            RUNTIME_SOURCE.contains(&format!("var {variable} = \"{event}\";")),
            RUNTIME_SOURCE.contains(subscription)
        ),
        (true, true)
    );
}

#[test]
fn source_visibility_change_reaches_seen_changed() {
    assert!(function_body("sourceVisibilityChanged").contains("seenChanged();"));
}

#[test]
fn seen_changed_catches_up_before_repaint() {
    let seen = function_body("seenChanged");

    assert!(at(seen, "catchUp();") < at(seen, "repaintForAWhile();"));
}
