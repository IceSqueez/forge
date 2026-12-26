#![expect(clippy::panic, reason = "test fixtures assert directly")]
use crate::common;
use crate::common::registry;

use std::collections::BTreeSet;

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
fn the_runtime_carries_a_hex_value_for_every_accent_the_form_offers() {
    let mapped = common::js_object_keys(RUNTIME_SOURCE, "var ACCENT_HEX = {");
    let offered: BTreeSet<String> = ACCENT_OPTIONS
        .iter()
        .map(|name| (*name).to_owned())
        .collect();

    assert_eq!(
        mapped, offered,
        "an accent the runtime cannot map falls back to mauve on every overlay that picks it"
    );
}

#[test]
fn the_runtime_paints_each_named_accent_with_the_hex_the_form_offers_for_it() {
    let mapped = common::js_block(RUNTIME_SOURCE, "var ACCENT_HEX = {");

    for (name, hex) in [
        (ACCENT_MAUVE, ACCENT_MAUVE_HEX),
        (ACCENT_SKY, ACCENT_SKY_HEX),
        (ACCENT_GREEN, ACCENT_GREEN_HEX),
        (ACCENT_PEACH, ACCENT_PEACH_HEX),
        (ACCENT_YELLOW, ACCENT_YELLOW_HEX),
        (ACCENT_RED, ACCENT_RED_HEX),
    ] {
        assert!(
            mapped.contains(&format!("{name}: \"{hex}\"")),
            "{name} is offered as {hex}, which is not the color the runtime paints"
        );
    }
}

#[test]
fn every_helper_a_generated_page_calls_is_one_the_runtime_publishes() {
    let published = common::js_object_keys(RUNTIME_SOURCE, "window.forge = Object.freeze({");

    for descriptor in registry().all() {
        for called in members_called_on(descriptor.page_assets().behavior, "forge.") {
            assert!(
                published.contains(&called),
                "{} calls forge.{called}, which the runtime never publishes",
                descriptor.id()
            );
        }
    }
}

#[test]
fn the_runtime_spells_the_preview_flag_and_its_auth_field_the_way_this_build_does() {
    for declaration in [
        format!("var PREVIEW_PARAM = \"{PREVIEW_PARAM}\";"),
        format!("var PREVIEW_VALUE = \"{PREVIEW_VALUE}\";"),
        format!("var PREVIEW_CONNECTION_FIELD = \"{PREVIEW_CONNECTION_FIELD}\";"),
    ] {
        assert!(
            RUNTIME_SOURCE.contains(&declaration),
            "the runtime does not state '{declaration}', so a preview link opens an ordinary page \
             or announces itself under a name the server never reads"
        );
    }
}

#[test]
fn a_page_declares_itself_a_preview_tab_exactly_when_it_is_previewing() {
    let identify = function_body("identify");

    assert!(
        identify.contains("frame[PREVIEW_CONNECTION_FIELD] = previewing;"),
        "the auth frame does not carry the preview reading, so every preview tab is counted as a \
         browser source"
    );
}

#[test]
fn the_runtime_fetches_the_sample_document_this_build_generates() {
    let declaration = format!("var SAMPLE_FILE = \"./{SAMPLE_FILE}\";");

    assert!(
        RUNTIME_SOURCE.contains(&declaration),
        "the runtime does not state '{declaration}', so a preview page fetches a file nothing writes"
    );
}

#[test]
fn the_runtime_publishes_the_size_properties_the_stylesheets_read_and_leaves_the_scale_to_them() {
    let declaration = format!("var TEXT_SIZE_PROPERTY = \"{TEXT_SIZE_PROPERTY}\";");
    assert!(
        RUNTIME_SOURCE.contains(&declaration),
        "the runtime does not state '{declaration}', so a page is handed a property no \
         stylesheet spends"
    );

    assert!(
        !RUNTIME_SOURCE.contains(&format!("\"{TEXT_SCALE_PROPERTY}\"")),
        "the runtime names {TEXT_SCALE_PROPERTY} as a value it can publish, which would scale \
         every kind by one ratio instead of by its own base"
    );
}

#[test]
fn a_size_reaches_the_page_in_the_unit_the_stylesheet_that_spends_it_expects() {
    let call = format!("applySize(TEXT_SIZE_PROPERTY, values.{TEXT_SIZE}, NO_UNIT);");
    assert!(
        RUNTIME_SOURCE.contains(&call),
        "the runtime does not state '{call}', so a size arrives in a unit its stylesheet \
         cannot multiply"
    );

    for unit in ["var PIXEL_UNIT = \"px\";", "var NO_UNIT = \"\";"] {
        assert!(
            RUNTIME_SOURCE.contains(unit),
            "the runtime does not state '{unit}'"
        );
    }
}

#[test]
fn a_size_the_record_leaves_out_is_taken_off_the_page_rather_than_published_as_zero() {
    let apply = function_body("applySize");

    assert!(
        apply.contains("value > 0"),
        "the runtime publishes a size of zero, which collapses the element the fallback would size"
    );
    assert!(
        apply.contains("removeProperty(property)"),
        "a size the record leaves out keeps whatever the property held, so the stylesheet fallback \
         never applies"
    );
}

#[test]
fn a_page_opened_without_the_preview_flag_never_delivers_the_sample_document() {
    let start = function_body("start");

    assert!(
        behind_the_preview_gate(start, "loadSample("),
        "a browser source on a live stream would deliver sample content to itself"
    );
}

#[test]
fn the_checkerboard_backdrop_is_painted_only_while_previewing() {
    let start = function_body("start");

    assert_eq!(
        RUNTIME_SOURCE.matches("paintCheckerboard();").count(),
        1,
        "the backdrop is painted from somewhere other than the preview branch"
    );
    assert!(
        behind_the_preview_gate(start, "paintCheckerboard();"),
        "a transparent browser source would be painted over with the preview backdrop"
    );
}

#[test]
fn only_a_previewed_overlay_replays_its_show_once_the_exit_has_played() {
    let replay = function_body("replayPreview");
    let show = function_body("show");

    assert!(
        at(replay, "if (!previewing") < at(replay, "window.setTimeout("),
        "a browser source on a live stream would replay its last show on its own"
    );
    assert!(
        show.contains("conceal(nodes, replayPreview)"),
        "a previewed overlay is not replayed after its exit, so its motion cannot be looked at twice"
    );
}

#[test]
fn the_runtime_loads_the_motion_engine_under_the_name_this_build_writes_beside_it() {
    let declaration = format!("var MOTION_ASSET = \"{MOTION_ASSET}\";");

    assert!(
        RUNTIME_SOURCE.contains(&declaration),
        "the runtime does not state '{declaration}', so every page loads a file nothing writes \
         and shows without motion"
    );
}

#[test]
fn no_look_plays_the_overlays_sound_on_top_of_the_runtime() {
    for descriptor in registry().all() {
        assert!(
            !members_called_on(descriptor.page_assets().behavior, "forge.").contains("sound"),
            "{} plays the sound itself on top of the runtime, so every show plays it twice",
            descriptor.id()
        );
    }
}

#[test]
fn each_margin_key_reaches_the_property_its_stylesheet_pads_by_as_a_share_of_its_own_axis() {
    for (key, property, vertical) in [
        (MARGIN_TOP, MARGIN_TOP_PROPERTY, true),
        (MARGIN_RIGHT, MARGIN_RIGHT_PROPERTY, false),
        (MARGIN_BOTTOM, MARGIN_BOTTOM_PROPERTY, true),
        (MARGIN_LEFT, MARGIN_LEFT_PROPERTY, false),
    ] {
        let side = format!("{{ key: \"{key}\", property: \"{property}\", vertical: {vertical} }}");

        assert!(
            RUNTIME_SOURCE.contains(&side),
            "the runtime does not state '{side}', so {key} pads the wrong side or by the wrong \
             axis of the box"
        );
    }
}

#[test]
fn the_runtime_listens_for_exactly_the_frame_names_the_server_pushes() {
    for (variable, pushed) in [
        ("CONTENT_FRAME", forge_overlay::CONTENT_FRAME),
        ("RELOAD_FRAME", forge_overlay::RELOAD_FRAME),
        ("CLEAR_FRAME", forge_overlay::CLEAR_FRAME),
        ("REMOVE_FRAME", forge_overlay::REMOVE_FRAME),
        ("AVATAR_FRAME", forge_overlay::AVATAR_FRAME),
    ] {
        let declaration = format!("var {variable} = \"{pushed}\";");
        assert!(
            RUNTIME_SOURCE.contains(&declaration),
            "the runtime no longer declares {declaration}"
        );
    }
}

#[test]
fn the_runtime_reads_every_field_an_avatar_frame_carries() {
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
        assert!(
            reader.contains(&format!("frame.{name}")),
            "the server pushes '{name}' on an avatar frame, which the runtime never reads"
        );
    }
}

#[test]
fn every_motion_call_the_runtime_makes_is_one_the_motion_engine_publishes() {
    let published = common::js_object_keys(MOTION_SOURCE, "window.forgeMotion = Object.freeze({");
    let called = members_called_on(RUNTIME_SOURCE, "engine.");

    let missing: BTreeSet<_> = called.difference(&published).collect();
    assert!(
        missing.is_empty(),
        "the runtime calls {missing:?} on the motion engine, which does not publish them, so \
         every page throws the first time it reaches that call"
    );
}

#[test]
fn the_runtime_catches_up_and_repaints_when_the_page_or_its_browser_source_changes_visibility() {
    for (variable, event, subscription, handler) in [
        (
            "VISIBILITY_EVENT",
            "visibilitychange",
            "document_.addEventListener(VISIBILITY_EVENT, seenChanged);",
            "seenChanged",
        ),
        (
            "SOURCE_VISIBLE_EVENT",
            "obsSourceVisibleChanged",
            "window.addEventListener(SOURCE_VISIBLE_EVENT, sourceVisibilityChanged);",
            "sourceVisibilityChanged",
        ),
    ] {
        let declaration = format!("var {variable} = \"{event}\";");
        assert!(
            RUNTIME_SOURCE.contains(&declaration) && RUNTIME_SOURCE.contains(subscription),
            "the runtime no longer reacts to {event}, so content delivered while nobody could \
             see the page stays frozen mid-entrance or an expired show appears late"
        );
        assert!(
            handler == "seenChanged" || function_body(handler).contains("seenChanged();"),
            "{event} no longer reaches seenChanged, so a static page shown again stays blank"
        );
    }
    let seen = function_body("seenChanged");
    assert!(
        at(seen, "catchUp();") < at(seen, "repaintForAWhile();"),
        "a page shown again must catch up on missed content before it starts repainting"
    );
}
