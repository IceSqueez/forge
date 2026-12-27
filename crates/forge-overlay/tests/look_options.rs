#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common;
use crate::common::{
    ALERT_KIND, BLANK_KIND, BLOB_IDENTITY, CHAT_KIND, FRAME_KIND, GOAL_KIND, LATEST_KIND,
    TICKER_KIND, registry, sub_alert_instance,
};

use forge_overlay::config::{
    ACCENT, BACKGROUND_COLOR, BACKGROUND_OPACITY, BORDER_COLOR, DEFAULT_BACKGROUND_COLOR,
    DEFAULT_BACKGROUND_OPACITY_PERCENT, IMAGE, IMAGE_HEIGHT, IMAGE_HEIGHT_MAX_PX,
    IMAGE_HEIGHT_MIN_PX, IMAGE_POSITION, IMAGE_POSITION_ABOVE, IMAGE_POSITION_BELOW,
    IMAGE_POSITION_LEFT, IMAGE_POSITION_OPTIONS, IMAGE_POSITION_RIGHT, KICK_ICON,
    LABEL_OFFSET_MAX_PX, LABEL_OFFSET_MIN_PX, LABEL_OFFSET_X, LABEL_OFFSET_Y, LABEL_SIDE,
    LABEL_SIDE_CENTER, LABEL_SIDE_LEFT, LABEL_SIDE_RIGHT, MAIN_TEXT_COLOR, TEXT_COLOR, TWITCH_ICON,
    YOUTUBE_ICON,
};
use forge_overlay::metrics::{
    ALERT, BORDER_COLOR_PROPERTY, CHAT, MAIN_TEXT_COLOR_PROPERTY, SURFACE_RGB, TEXT_COLOR_PROPERTY,
};
use forge_overlay::{
    GENERATED_MEDIA_DIRECTORY, ImageReference, MediaSlot, OverlayConfig, OverlayError,
    OverlayMedia, PreviewAccent, PreviewImage, PreviewImageSide, PreviewLabel, PreviewLabelSide,
    PreviewSurface, RUNTIME_SOURCE, ResolvedMedia, config_document, effective_overlay_config,
    glyph_media, hex_color_channels, image_reference, image_references, media_slot,
    validate_overlay_config,
};
use forge_types::{NamesLanguage, Variant};
use rstest::rstest;
use serde_json::Value;

const GIF: &str = "gif";
const PNG: &str = "png";
const WHITE: [u8; 3] = [255, 255, 255];
const TEXT_KINDS: [&str; 6] = [
    ALERT_KIND,
    CHAT_KIND,
    FRAME_KIND,
    GOAL_KIND,
    LATEST_KIND,
    TICKER_KIND,
];

fn text(key: &str, value: &str) -> OverlayConfig {
    OverlayConfig::from([(key.to_owned(), Variant::String(value.to_owned()))])
}

fn number(key: &str, value: i64) -> OverlayConfig {
    OverlayConfig::from([(key.to_owned(), Variant::Int(value))])
}

fn composition(kind_id: &str, stored: OverlayConfig) -> forge_overlay::PreviewComposition {
    let reg = registry();
    let descriptor = reg.get(kind_id).expect("the kind ships in this build");
    descriptor.preview(
        &effective_overlay_config(descriptor, &stored),
        NamesLanguage::En,
    )
}

fn accepts(kind_id: &str, config: &OverlayConfig) -> bool {
    let reg = registry();
    let descriptor = reg.get(kind_id).expect("the kind ships in this build");
    validate_overlay_config(descriptor, config).is_ok()
}

fn page_config(stored: OverlayConfig, media: OverlayMedia) -> Value {
    kind_page_config(ALERT_KIND, stored, media)
}

fn kind_page_config(kind_id: &str, stored: OverlayConfig, media: OverlayMedia) -> Value {
    let reg = registry();
    let descriptor = reg.get(kind_id).expect("the kind ships in this build");
    let mut instance = sub_alert_instance(kind_id);
    instance.config = stored;
    instance.media = media;
    let document = config_document(&instance, descriptor).expect("the config document builds");
    let parsed: Value = serde_json::from_str(&document).expect("the document is valid JSON");
    parsed["config"].clone()
}

fn page_assets(kind_id: &str) -> forge_overlay::PageAssets {
    registry()
        .get(kind_id)
        .expect("the kind ships in this build")
        .page_assets()
}

fn surface(rgb: [u8; 3], alpha: f32) -> PreviewSurface {
    PreviewSurface { rgb, alpha }
}

fn chosen_surface() -> OverlayConfig {
    let mut chosen = text(BACKGROUND_COLOR, "#123456");
    chosen.extend(number(BACKGROUND_OPACITY, 40));
    chosen
}

mod surface {
    use super::*;

    #[test]
    fn default_color_matches_metrics_rgb() {
        assert_eq!(
            hex_color_channels(DEFAULT_BACKGROUND_COLOR),
            Some(SURFACE_RGB)
        );
    }

    #[test]
    fn default_opacity_matches_metrics_alpha() {
        let percent =
            f32::from(u8::try_from(DEFAULT_BACKGROUND_OPACITY_PERCENT).expect("a percent"));

        assert!((percent - ALERT.surface_alpha * 100.0).abs() < 0.001);
    }

    #[test]
    fn page_fallback_is_default_color() {
        assert!(page_assets(ALERT_KIND).behavior.contains(&format!(
            "var FALLBACK_SURFACE = \"{DEFAULT_BACKGROUND_COLOR}\";"
        )));
    }

    #[rstest]
    #[case::alert(ALERT_KIND)]
    #[case::chat(CHAT_KIND)]
    fn default_page_color_matches_stylesheet(#[case] kind_id: &str) {
        let config = kind_page_config(kind_id, OverlayConfig::new(), OverlayMedia::default());
        let color = config[BACKGROUND_COLOR].as_str().expect("a color text");
        let percent = config[BACKGROUND_OPACITY].as_i64().expect("a percent");
        let [red, green, blue] = hex_color_channels(color).expect("a hex color");
        let painted = format!(
            "background: rgba({red}, {green}, {blue}, {});",
            percent as f64 / 100.0
        );

        assert!(page_assets(kind_id).style.contains(&painted), "{painted}");
    }

    #[test]
    fn page_paints_from_color_and_opacity_keys() {
        let behavior = page_assets(ALERT_KIND).behavior;
        let paint = common::js_function(behavior, "paintSurface");

        assert!(
            behavior.contains("var PERCENT = 100;")
                && paint.contains("opacity / PERCENT")
                && paint.contains("config.background_color")
                && paint.contains("config.background_opacity")
        );
    }

    #[rstest]
    #[case::empty("", true)]
    #[case::hex("#123456", true)]
    #[case::name("red", false)]
    #[case::short("#12", false)]
    #[case::url("url(http://x)", false)]
    fn background_color_validation(#[case] value: &str, #[case] accepted: bool) {
        assert_eq!(
            accepts(ALERT_KIND, &text(BACKGROUND_COLOR, value)),
            accepted
        );
    }

    #[rstest]
    #[case::min(0, true)]
    #[case::max(100, true)]
    #[case::below_min(-1, false)]
    #[case::above_max(101, false)]
    fn opacity_bounds(#[case] value: i64, #[case] accepted: bool) {
        assert_eq!(
            accepts(ALERT_KIND, &number(BACKGROUND_OPACITY, value)),
            accepted
        );
    }

    #[rstest]
    #[case::alert_default(ALERT_KIND, OverlayConfig::new(), surface(SURFACE_RGB, ALERT.surface_alpha))]
    #[case::alert_chosen(ALERT_KIND, chosen_surface(), surface([18, 52, 86], 0.4))]
    #[case::alert_cleared_color(
        ALERT_KIND,
        text(BACKGROUND_COLOR, ""),
        surface(SURFACE_RGB, ALERT.surface_alpha)
    )]
    #[case::chat_default(CHAT_KIND, OverlayConfig::new(), surface(SURFACE_RGB, CHAT.surface_alpha))]
    #[case::chat_chosen(CHAT_KIND, chosen_surface(), surface([18, 52, 86], 0.4))]
    fn preview_follows_choice(
        #[case] kind_id: &str,
        #[case] stored: OverlayConfig,
        #[case] expected: PreviewSurface,
    ) {
        assert_eq!(composition(kind_id, stored).surface, Some(expected));
    }

    #[test]
    fn preview_absent_for_frame() {
        assert_eq!(composition(FRAME_KIND, OverlayConfig::new()).surface, None);
    }

    #[rstest]
    #[case::over(number(BACKGROUND_OPACITY, 150), 1.0)]
    #[case::under(number(BACKGROUND_OPACITY, -5), 0.0)]
    #[case::text(text(BACKGROUND_OPACITY, "half"), ALERT.surface_alpha)]
    fn preview_clamps_opacity(#[case] stored: OverlayConfig, #[case] expected_alpha: f32) {
        let surface = composition(ALERT_KIND, stored)
            .surface
            .expect("an alert has a surface");

        assert_eq!(surface.alpha, expected_alpha);
    }
}

mod hex_color_channels {
    use super::*;

    #[rstest]
    #[case::black("#000000", [0, 0, 0])]
    #[case::mixed_case("#ffFFff", [255, 255, 255])]
    #[case::digits("#123456", [18, 52, 86])]
    fn parses_valid_hex(#[case] value: &str, #[case] expected: [u8; 3]) {
        assert_eq!(hex_color_channels(value), Some(expected));
    }

    #[rstest]
    #[case::five_digits("#12345")]
    #[case::seven_digits("#1234567")]
    #[case::no_hash("123456")]
    #[case::non_hex_digit("#12345g")]
    #[case::sign("#+12345")]
    #[case::non_ascii("#ééé")]
    #[case::leading_space(" #123456")]
    #[case::empty("")]
    fn rejects_malformed(#[case] value: &str) {
        assert_eq!(hex_color_channels(value), None);
    }
}

mod image {
    use super::*;

    #[test]
    fn stock_markup_has_no_picture() {
        assert!(!page_assets(ALERT_KIND).markup.contains("picture"));
    }

    #[test]
    fn message_wrapper_is_display_contents() {
        assert!(
            page_assets(ALERT_KIND)
                .style
                .contains(".message {\n  display: contents;\n}")
        );
    }

    #[test]
    fn untouched_config_document_has_no_image() {
        let config = page_config(OverlayConfig::new(), OverlayMedia::default());

        assert_eq!(config[IMAGE], Value::String(String::new()));
    }

    const LIBRARY_IMAGE_FIELDS: [(&str, &str); 4] = [
        (ALERT_KIND, IMAGE),
        (CHAT_KIND, TWITCH_ICON),
        (CHAT_KIND, YOUTUBE_ICON),
        (CHAT_KIND, KICK_ICON),
    ];

    #[rstest]
    fn field_accepts_empty_or_library_reference(
        #[values(LIBRARY_IMAGE_FIELDS[0], LIBRARY_IMAGE_FIELDS[1], LIBRARY_IMAGE_FIELDS[2], LIBRARY_IMAGE_FIELDS[3])]
        field: (&str, &str),
        #[values(String::new(), image_reference(BLOB_IDENTITY))] value: String,
    ) {
        let (kind_id, key) = field;

        assert!(accepts(kind_id, &text(key, &value)));
    }

    #[rstest]
    fn field_rejects(
        #[values(LIBRARY_IMAGE_FIELDS[0], LIBRARY_IMAGE_FIELDS[1], LIBRARY_IMAGE_FIELDS[2], LIBRARY_IMAGE_FIELDS[3])]
        field: (&str, &str),
        #[values(
            "heart",
            "/etc/passwd",
            "../secret.gif",
            "image:",
            "image:../../etc/passwd",
            "image:/abs/file.gif",
            "image:a/b",
            "image:a\\b",
            "image:%2e%2e",
            "image:wave.gif",
            "image:a b",
            "image:abc\n",
            "image:ABC",
            "image:a_b",
            "image:рисунок",
            "IMAGE:abc",
            " image:abc",
            "clip:01j9p4s2m7q8v3x5y6z7a8b9c0"
        )]
        value: &str,
    ) {
        let (kind_id, key) = field;
        let verdict = validate_overlay_config(
            registry().get(kind_id).expect("the kind ships"),
            &text(key, value),
        );

        assert!(
            matches!(&verdict, Err(OverlayError::UnknownChoice { key: refused, .. }) if refused == key),
            "{verdict:?}"
        );
    }

    #[rstest]
    #[case::min(IMAGE_HEIGHT_MIN_PX, true)]
    #[case::max(IMAGE_HEIGHT_MAX_PX, true)]
    #[case::below_min(IMAGE_HEIGHT_MIN_PX - 1, false)]
    #[case::above_max(IMAGE_HEIGHT_MAX_PX + 1, false)]
    fn height_bounds(#[case] value: i64, #[case] accepted: bool) {
        assert_eq!(accepts(ALERT_KIND, &number(IMAGE_HEIGHT, value)), accepted);
    }

    #[test]
    fn position_accepts_offered_options() {
        for position in IMAGE_POSITION_OPTIONS {
            assert!(
                accepts(ALERT_KIND, &text(IMAGE_POSITION, position)),
                "{position}"
            );
        }
    }

    #[test]
    fn position_rejects_unknown() {
        assert!(!accepts(ALERT_KIND, &text(IMAGE_POSITION, "diagonal")));
    }

    #[test]
    fn key_is_image_media_slot() {
        assert_eq!(media_slot(IMAGE), Some(MediaSlot::Image));
    }

    #[test]
    fn references_include_image_key() {
        let config = text(IMAGE, &image_reference(BLOB_IDENTITY));

        assert_eq!(
            image_references(&config),
            vec![ImageReference {
                key: IMAGE.to_owned(),
                image: BLOB_IDENTITY.to_owned(),
            }]
        );
    }

    #[test]
    fn glyph_name_not_resolved_as_glyph() {
        assert_eq!(glyph_media(&text(IMAGE, "heart")), OverlayMedia::default());
    }

    #[test]
    fn preview_absent_without_image() {
        assert_eq!(composition(ALERT_KIND, OverlayConfig::new()).image, None);
    }

    #[test]
    fn preview_defaults_above_at_default_height() {
        assert_eq!(
            composition(ALERT_KIND, text(IMAGE, &image_reference(BLOB_IDENTITY))).image,
            Some(PreviewImage {
                side: PreviewImageSide::Above,
                height: 120,
            })
        );
    }

    #[rstest]
    #[case::above(IMAGE_POSITION_ABOVE, PreviewImageSide::Above)]
    #[case::below(IMAGE_POSITION_BELOW, PreviewImageSide::Below)]
    #[case::left(IMAGE_POSITION_LEFT, PreviewImageSide::Left)]
    #[case::right(IMAGE_POSITION_RIGHT, PreviewImageSide::Right)]
    #[case::unknown_falls_back_to_above("diagonal", PreviewImageSide::Above)]
    fn preview_places_image(#[case] position: &str, #[case] side: PreviewImageSide) {
        let mut placed = text(IMAGE, &image_reference(BLOB_IDENTITY));
        placed.extend(text(IMAGE_POSITION, position));
        placed.extend(number(IMAGE_HEIGHT, 90));

        assert_eq!(
            composition(ALERT_KIND, placed).image,
            Some(PreviewImage { side, height: 90 })
        );
    }
}

mod config_document {
    use super::*;

    #[rstest]
    #[case::image(ALERT_KIND, IMAGE, GIF)]
    #[case::twitch_icon(CHAT_KIND, TWITCH_ICON, PNG)]
    #[case::youtube_icon(CHAT_KIND, YOUTUBE_ICON, PNG)]
    #[case::kick_icon(CHAT_KIND, KICK_ICON, PNG)]
    fn media_key_resolves_to_generated_file(
        #[case] kind_id: &str,
        #[case] key: &str,
        #[case] extension: &str,
    ) {
        let resolved = ResolvedMedia::new(key, BLOB_IDENTITY, extension, b"bytes".to_vec())
            .expect("a content id is a token");

        let served = kind_page_config(
            kind_id,
            text(key, &image_reference(BLOB_IDENTITY)),
            OverlayMedia {
                resolved: vec![resolved],
                issues: Vec::new(),
            },
        );

        assert_eq!(
            served[key],
            format!("{GENERATED_MEDIA_DIRECTORY}/{BLOB_IDENTITY}.{extension}")
        );
    }

    #[rstest]
    #[case::image(ALERT_KIND, IMAGE)]
    #[case::twitch_icon(CHAT_KIND, TWITCH_ICON)]
    #[case::youtube_icon(CHAT_KIND, YOUTUBE_ICON)]
    #[case::kick_icon(CHAT_KIND, KICK_ICON)]
    fn unresolved_media_key_is_empty(#[case] kind_id: &str, #[case] key: &str) {
        let unresolved = kind_page_config(
            kind_id,
            text(key, &image_reference(BLOB_IDENTITY)),
            OverlayMedia::default(),
        );

        assert_eq!(unresolved[key], "");
    }
}

mod colors {
    use super::*;

    #[rstest]
    #[case::text_alert(ALERT_KIND, TEXT_COLOR, "#ff8800")]
    #[case::border_alert(ALERT_KIND, BORDER_COLOR, "#ff8800")]
    #[case::text_frame(FRAME_KIND, TEXT_COLOR, "#FF8800")]
    #[case::border_frame(FRAME_KIND, BORDER_COLOR, "#FF8800")]
    fn ink_accepts_hex(#[case] kind_id: &str, #[case] key: &str, #[case] value: &str) {
        assert!(accepts(kind_id, &text(key, value)));
    }

    #[rstest]
    fn ink_rejects(
        #[values(TEXT_COLOR, BORDER_COLOR)] key: &str,
        #[values("teal", "#ff88", "ff8800", "var(--x)", "")] refused: &str,
    ) {
        assert!(!accepts(ALERT_KIND, &text(key, refused)));
    }

    #[test]
    fn preview_custom_ink_is_custom_accent() {
        assert_eq!(
            composition(ALERT_KIND, text(BORDER_COLOR, "#ff8800")).border_color,
            PreviewAccent::Custom([255, 136, 0])
        );
    }

    #[test]
    fn preview_named_ink_stays_named() {
        assert_eq!(
            composition(ALERT_KIND, text(TEXT_COLOR, "sky")).text_color,
            PreviewAccent::Sky
        );
    }

    #[rstest]
    #[case::custom(PreviewAccent::Custom([0, 0, 0]), None)]
    #[case::named(PreviewAccent::Sky, Some("sky"))]
    fn accent_name(#[case] accent: PreviewAccent, #[case] expected: Option<&str>) {
        assert_eq!(accent.name(), expected);
    }

    #[rstest]
    #[case::mauve("mauve", [0xcb, 0xa6, 0xf7])]
    #[case::sky("sky", [0x89, 0xdc, 0xeb])]
    #[case::green("green", [0xa6, 0xe3, 0xa1])]
    #[case::peach("peach", [0xfa, 0xb3, 0x87])]
    #[case::yellow("yellow", [0xf9, 0xe2, 0xaf])]
    #[case::red("red", [0xf3, 0x8b, 0xa8])]
    #[case::hex_lower("#102030", [0x10, 0x20, 0x30])]
    #[case::hex_upper("#ABCDEF", [0xab, 0xcd, 0xef])]
    #[case::unknown("flamingo", [0xcb, 0xa6, 0xf7])]
    #[case::empty("", [0xcb, 0xa6, 0xf7])]
    fn accent_channels_from_stored(#[case] stored: &str, #[case] channels: [u8; 3]) {
        assert_eq!(PreviewAccent::from_stored(stored).channels(), channels);
    }
}

mod runtime {
    use super::*;

    #[test]
    fn declares_custom_accent_pattern() {
        assert!(RUNTIME_SOURCE.contains("var CUSTOM_ACCENT = /^#[0-9a-f]{6}$/i;"));
    }

    #[test]
    fn palette_color_passes_hex_and_maps_names() {
        let palette_color: String = common::js_function(RUNTIME_SOURCE, "paletteColor")
            .split_whitespace()
            .collect();

        assert!(
            palette_color
                .contains("returnCUSTOM_ACCENT.test(value)?value:ACCENT_HEX[value]||fallback;")
        );
    }

    #[rstest]
    #[case::main_text("MAIN_TEXT_COLOR_PROPERTY", MAIN_TEXT_COLOR_PROPERTY)]
    #[case::text("TEXT_COLOR_PROPERTY", TEXT_COLOR_PROPERTY)]
    #[case::border("BORDER_COLOR_PROPERTY", BORDER_COLOR_PROPERTY)]
    fn declares_color_property(#[case] constant: &str, #[case] property: &str) {
        assert!(RUNTIME_SOURCE.contains(&format!("var {constant} = \"{property}\";")));
    }

    #[rstest]
    #[case::main_text(
        "MAIN_TEXT_COLOR_PROPERTY",
        MAIN_TEXT_COLOR,
        "FALLBACK_MAIN_TEXT_COLOR"
    )]
    #[case::text("TEXT_COLOR_PROPERTY", TEXT_COLOR, "FALLBACK_ACCENT")]
    #[case::border("BORDER_COLOR_PROPERTY", BORDER_COLOR, "FALLBACK_ACCENT")]
    fn sets_color_property_from_key_and_fallback(
        #[case] constant: &str,
        #[case] key: &str,
        #[case] fallback: &str,
    ) {
        let compact: String = common::js_function(RUNTIME_SOURCE, "applyAppearance")
            .split_whitespace()
            .collect();

        assert!(compact.contains(&format!(
            "setProperty({constant},paletteColor(values.{key},{fallback})"
        )));
    }
}

mod main_text_color {
    use super::*;

    fn legacy_cases() -> [OverlayConfig; 2] {
        [text(ACCENT, "#102030"), text(TEXT_COLOR, "sky")]
    }

    #[test]
    fn runtime_fallback_is_white() {
        let fallback = RUNTIME_SOURCE
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("var FALLBACK_MAIN_TEXT_COLOR = \"")
            })
            .and_then(|rest| rest.strip_suffix("\";"))
            .expect("the runtime declares a main text fallback");

        assert_eq!(hex_color_channels(fallback), Some(WHITE));
    }

    #[rstest]
    fn legacy_page_gets_white(
        #[values(
            TEXT_KINDS[0],
            TEXT_KINDS[1],
            TEXT_KINDS[2],
            TEXT_KINDS[3],
            TEXT_KINDS[4],
            TEXT_KINDS[5]
        )]
        kind_id: &str,
        #[values(0, 1)] legacy: usize,
    ) {
        let page = kind_page_config(
            kind_id,
            legacy_cases()[legacy].clone(),
            OverlayMedia::default(),
        );
        let delivered = page[MAIN_TEXT_COLOR].as_str().unwrap_or_default();

        assert_eq!(hex_color_channels(delivered), Some(WHITE));
    }

    #[rstest]
    fn legacy_preview_is_white(
        #[values(
            TEXT_KINDS[0],
            TEXT_KINDS[1],
            TEXT_KINDS[2],
            TEXT_KINDS[3],
            TEXT_KINDS[4],
            TEXT_KINDS[5]
        )]
        kind_id: &str,
        #[values(0, 1)] legacy: usize,
    ) {
        assert_eq!(
            composition(kind_id, legacy_cases()[legacy].clone()).main_text_color,
            PreviewAccent::Custom(WHITE)
        );
    }

    #[rstest]
    fn accepts_hex(
        #[values(
            TEXT_KINDS[0],
            TEXT_KINDS[1],
            TEXT_KINDS[2],
            TEXT_KINDS[3],
            TEXT_KINDS[4],
            TEXT_KINDS[5]
        )]
        kind_id: &str,
        #[values("#ff8800", "#FF8800", "#000000")] accepted: &str,
    ) {
        assert!(accepts(kind_id, &text(MAIN_TEXT_COLOR, accepted)));
    }

    #[rstest]
    fn rejects_non_hex(
        #[values(
            TEXT_KINDS[0],
            TEXT_KINDS[1],
            TEXT_KINDS[2],
            TEXT_KINDS[3],
            TEXT_KINDS[4],
            TEXT_KINDS[5]
        )]
        kind_id: &str,
        #[values("sky", "mauve", "", "ff8800", "#ff88", "var(--x)")] refused: &str,
    ) {
        assert!(!accepts(kind_id, &text(MAIN_TEXT_COLOR, refused)));
    }

    #[rstest]
    fn preview_uses_chosen_hex(
        #[values(
            TEXT_KINDS[0],
            TEXT_KINDS[1],
            TEXT_KINDS[2],
            TEXT_KINDS[3],
            TEXT_KINDS[4],
            TEXT_KINDS[5]
        )]
        kind_id: &str,
    ) {
        assert_eq!(
            composition(kind_id, text(MAIN_TEXT_COLOR, "#FF8800")).main_text_color,
            PreviewAccent::Custom([255, 136, 0])
        );
    }

    #[test]
    fn offered_only_by_visual_page() {
        for descriptor in registry().all() {
            let offers = descriptor
                .config_fields()
                .iter()
                .any(|sectioned| sectioned.field.key() == MAIN_TEXT_COLOR);

            assert_eq!(offers, descriptor.has_visual_page(), "{}", descriptor.id());
        }
    }

    #[test]
    fn blank_look_offers_none() {
        let reg = registry();
        let blank = reg.get(BLANK_KIND).expect("the blank look ships");

        assert!(
            !blank
                .config_fields()
                .iter()
                .any(|sectioned| sectioned.field.key() == MAIN_TEXT_COLOR)
        );
    }
}

mod frame_label {
    use super::*;

    fn placed(side: &str, offset_x: i64, offset_y: i64) -> OverlayConfig {
        let mut stored = text(LABEL_SIDE, side);
        stored.extend(number(LABEL_OFFSET_X, offset_x));
        stored.extend(number(LABEL_OFFSET_Y, offset_y));
        stored
    }

    #[rstest]
    #[case::x_min(number(LABEL_OFFSET_X, LABEL_OFFSET_MIN_PX), true)]
    #[case::y_max(number(LABEL_OFFSET_Y, LABEL_OFFSET_MAX_PX), true)]
    #[case::x_below_min(number(LABEL_OFFSET_X, LABEL_OFFSET_MIN_PX - 1), false)]
    #[case::y_above_max(number(LABEL_OFFSET_Y, LABEL_OFFSET_MAX_PX + 1), false)]
    fn offset_bounds(#[case] config: OverlayConfig, #[case] accepted: bool) {
        assert_eq!(accepts(FRAME_KIND, &config), accepted);
    }

    #[test]
    fn rejects_unknown_side() {
        assert!(!accepts(FRAME_KIND, &text(LABEL_SIDE, "diagonal")));
    }

    #[test]
    fn preview_default_is_left_zero_offset() {
        assert_eq!(
            composition(FRAME_KIND, OverlayConfig::new()).label,
            Some(PreviewLabel {
                side: PreviewLabelSide::Left,
                offset_x: 0,
                offset_y: 0,
            })
        );
    }

    #[test]
    fn preview_clamps_side_and_offsets() {
        let wild = placed("diagonal", LABEL_OFFSET_MAX_PX + 1, LABEL_OFFSET_MIN_PX - 1);

        assert_eq!(
            composition(FRAME_KIND, wild).label,
            Some(PreviewLabel {
                side: PreviewLabelSide::Left,
                offset_x: 4000,
                offset_y: -4000,
            })
        );
    }

    #[rstest]
    #[case::left(LABEL_SIDE_LEFT, PreviewLabelSide::Left)]
    #[case::center(LABEL_SIDE_CENTER, PreviewLabelSide::Center)]
    #[case::right(LABEL_SIDE_RIGHT, PreviewLabelSide::Right)]
    fn preview_places_label(#[case] side: &str, #[case] expected: PreviewLabelSide) {
        assert_eq!(
            composition(FRAME_KIND, placed(side, -30, 45)).label,
            Some(PreviewLabel {
                side: expected,
                offset_x: -30,
                offset_y: 45,
            })
        );
    }

    #[test]
    fn preview_absent_for_alert() {
        assert_eq!(composition(ALERT_KIND, OverlayConfig::new()).label, None);
    }

    #[test]
    fn style_draws_label_above_frame() {
        let assets = page_assets(FRAME_KIND);

        assert!(
            assets.style.contains("z-index: 1;\n  left: 22px;")
                && assets.style.contains("var(--label-x, 0px)")
                && assets.behavior.contains("label.dataset.side")
        );
    }

    #[test]
    fn config_document_carries_placement() {
        let moved = kind_page_config(
            FRAME_KIND,
            placed(LABEL_SIDE_RIGHT, -30, 45),
            OverlayMedia::default(),
        );

        assert_eq!(
            [
                moved[LABEL_SIDE].clone(),
                moved[LABEL_OFFSET_X].clone(),
                moved[LABEL_OFFSET_Y].clone(),
            ],
            [
                Value::from(LABEL_SIDE_RIGHT),
                Value::from(-30),
                Value::from(45)
            ]
        );
    }

    #[rstest]
    #[case::side(LABEL_SIDE)]
    #[case::offset_x(LABEL_OFFSET_X)]
    #[case::offset_y(LABEL_OFFSET_Y)]
    fn page_reads_placement_key(#[case] key: &str) {
        let place = common::js_function(page_assets(FRAME_KIND).behavior, "placeLabel");

        assert!(place.contains(&format!("config.{key}")));
    }

    #[rstest]
    #[case::center(LABEL_SIDE_CENTER)]
    #[case::right(LABEL_SIDE_RIGHT)]
    fn style_has_rule_for_side(#[case] side: &str) {
        assert!(
            page_assets(FRAME_KIND)
                .style
                .contains(&format!(".corner[data-side=\"{side}\"]"))
        );
    }
}
