use crate::common::{
    ALERT_KIND, BLANK_KIND, CARD_KIND, CHAT_KIND, FRAME_KIND, GOAL_KIND, LATEST_KIND, TICKER_KIND,
    registry, text, with_kind,
};

use forge_overlay::config::{
    DESIGN_HEIGHT, DESIGN_SIZE_MAX_PX, DESIGN_SIZE_MIN_PX, DESIGN_WIDTH, MARGIN_BOTTOM,
    MARGIN_LEFT, MARGIN_MAX_PERCENT, MARGIN_MIN_PERCENT, MARGIN_RIGHT, MARGIN_TOP, POSITION,
    TEXT_SIZE, TEXT_SIZE_MAX_PX, TEXT_SIZE_MIN_PX,
};
use forge_overlay::{
    ContentMargins, DesignSize, OverlayConfig, OverlayError, OverlayKindDescriptor, PreviewCanvas,
    PreviewElement, effective_overlay_config, validate_overlay_config,
};
use forge_registry::FormField;
use forge_types::Variant;
use rstest::rstest;

fn one(key: &str, value: Variant) -> OverlayConfig {
    OverlayConfig::from([(key.to_owned(), value)])
}

fn drawn(kind_id: &str, stored: &OverlayConfig) -> PreviewElement {
    with_kind(kind_id, |descriptor| {
        descriptor
            .preview(
                &effective_overlay_config(descriptor, stored),
                forge_types::NamesLanguage::En,
            )
            .element
    })
}

fn offers(descriptor: &dyn OverlayKindDescriptor, key: &str) -> bool {
    descriptor
        .config_fields()
        .iter()
        .any(|sectioned| sectioned.field.key() == key)
}

fn position_options(descriptor: &dyn OverlayKindDescriptor) -> Option<&'static [&'static str]> {
    descriptor
        .config_fields()
        .into_iter()
        .find_map(|sectioned| match sectioned.field {
            FormField::Select {
                key: POSITION,
                options,
                ..
            } => Some(options),
            _ => None,
        })
}

mod text_size {
    use super::*;

    #[rstest]
    #[case::alert(ALERT_KIND, 20)]
    #[case::card(CARD_KIND, 20)]
    #[case::chat(CHAT_KIND, 13)]
    #[case::frame(FRAME_KIND, 13)]
    #[case::goal(GOAL_KIND, 14)]
    #[case::latest(LATEST_KIND, 20)]
    #[case::ticker(TICKER_KIND, 19)]
    fn stylesheet_falls_back_to_base(#[case] kind_id: &str, #[case] base: u32) {
        let fallback = format!("--text-scale: calc(var(--text-size, {base}) / {base});");

        assert!(with_kind(kind_id, |descriptor| descriptor
            .page_assets()
            .style
            .contains(&fallback)));
    }

    #[rstest]
    #[case::alert(ALERT_KIND, 20)]
    #[case::card(CARD_KIND, 20)]
    #[case::chat(CHAT_KIND, 13)]
    #[case::frame(FRAME_KIND, 13)]
    #[case::goal(GOAL_KIND, 14)]
    #[case::latest(LATEST_KIND, 20)]
    #[case::ticker(TICKER_KIND, 19)]
    fn default_matches_base(#[case] kind_id: &str, #[case] base: u32) {
        assert_eq!(
            with_kind(kind_id, |descriptor| descriptor
                .default_config()
                .get(TEXT_SIZE)
                .cloned()),
            Some(Variant::Int(i64::from(base)))
        );
    }

    #[rstest]
    #[case::alert(ALERT_KIND, Some(20))]
    #[case::blank(BLANK_KIND, None)]
    #[case::card(CARD_KIND, Some(20))]
    #[case::chat(CHAT_KIND, Some(13))]
    #[case::frame(FRAME_KIND, Some(13))]
    #[case::goal(GOAL_KIND, Some(14))]
    #[case::latest(LATEST_KIND, Some(20))]
    #[case::ticker(TICKER_KIND, Some(19))]
    fn preview_defaults_to_base(#[case] kind_id: &str, #[case] base: Option<u32>) {
        let element = with_kind(kind_id, |descriptor| {
            descriptor
                .preview(&OverlayConfig::new(), forge_types::NamesLanguage::En)
                .element
        });

        assert_eq!(element.text_size, base);
    }

    #[rstest]
    #[case::alert_base(ALERT_KIND, 20, 1.0)]
    #[case::alert_double(ALERT_KIND, 40, 2.0)]
    #[case::alert_half(ALERT_KIND, 10, 0.5)]
    #[case::chat_base(CHAT_KIND, 13, 1.0)]
    #[case::chat_double(CHAT_KIND, 26, 2.0)]
    #[case::frame_base(FRAME_KIND, 13, 1.0)]
    #[case::frame_double(FRAME_KIND, 26, 2.0)]
    #[case::goal_base(GOAL_KIND, 14, 1.0)]
    #[case::goal_double(GOAL_KIND, 28, 2.0)]
    #[case::goal_half(GOAL_KIND, 7, 0.5)]
    #[case::latest_base(LATEST_KIND, 20, 1.0)]
    #[case::latest_double(LATEST_KIND, 40, 2.0)]
    #[case::latest_half(LATEST_KIND, 10, 0.5)]
    #[case::ticker_base(TICKER_KIND, 19, 1.0)]
    #[case::ticker_double(TICKER_KIND, 38, 2.0)]
    fn scale_is_ratio_to_base(#[case] kind_id: &str, #[case] chosen: u32, #[case] expected: f32) {
        let sizing = with_kind(kind_id, |descriptor| descriptor.sizing())
            .expect("a kind that draws a page has a sizing table");

        assert_eq!(sizing.text_scale(chosen), expected);
    }

    #[rstest]
    #[case::in_range(30, 30)]
    #[case::at_min(TEXT_SIZE_MIN_PX, 8)]
    #[case::below_min(TEXT_SIZE_MIN_PX - 1, 8)]
    #[case::above_min(TEXT_SIZE_MIN_PX + 1, 9)]
    #[case::below_max(TEXT_SIZE_MAX_PX - 1, 199)]
    #[case::at_max(TEXT_SIZE_MAX_PX, 200)]
    #[case::above_max(TEXT_SIZE_MAX_PX + 1, 200)]
    #[case::zero(0, 8)]
    #[case::negative(-1, 8)]
    #[case::i64_min(i64::MIN, 8)]
    #[case::i64_max(i64::MAX, 200)]
    fn preview_clamps_stored_pixels(#[case] stored: i64, #[case] expected: u32) {
        let element = drawn(ALERT_KIND, &one(TEXT_SIZE, Variant::Int(stored)));

        assert_eq!(element.text_size, Some(expected));
    }

    #[rstest]
    #[case::float(Variant::Float(30.0))]
    #[case::text(text("30"))]
    #[case::bool(Variant::Bool(true))]
    fn preview_falls_back_for_non_int(#[case] stored: Variant) {
        let element = drawn(ALERT_KIND, &one(TEXT_SIZE, stored));

        assert_eq!(element.text_size, Some(20));
    }
}

mod box_layout {
    use super::*;

    #[rstest]
    #[case::alert(ALERT_KIND, 800, 600, ContentMargins::even(10))]
    #[case::ticker(TICKER_KIND, 1920, 96, ContentMargins::NONE)]
    #[case::goal(GOAL_KIND, 640, 160, ContentMargins::NONE)]
    #[case::latest(LATEST_KIND, 600, 96, ContentMargins::NONE)]
    #[case::chat(CHAT_KIND, 400, 600, ContentMargins::NONE)]
    #[case::frame(FRAME_KIND, 1280, 720, ContentMargins::NONE)]
    fn preview_default_canvas_and_margins(
        #[case] kind_id: &str,
        #[case] width: u32,
        #[case] height: u32,
        #[case] margins: ContentMargins,
    ) {
        let composition = with_kind(kind_id, |descriptor| {
            descriptor.preview(
                &effective_overlay_config(descriptor, &OverlayConfig::new()),
                forge_types::NamesLanguage::En,
            )
        });

        assert_eq!(
            (composition.canvas, composition.margins),
            (PreviewCanvas { width, height }, margins)
        );
    }

    fn bounds_of(key: &str) -> (i64, i64) {
        if key == DESIGN_WIDTH || key == DESIGN_HEIGHT {
            (DESIGN_SIZE_MIN_PX, DESIGN_SIZE_MAX_PX)
        } else {
            (MARGIN_MIN_PERCENT, MARGIN_MAX_PERCENT)
        }
    }

    #[rstest]
    fn accepts_in_bounds(
        #[values(
            DESIGN_WIDTH,
            DESIGN_HEIGHT,
            MARGIN_TOP,
            MARGIN_RIGHT,
            MARGIN_BOTTOM,
            MARGIN_LEFT
        )]
        key: &str,
    ) {
        let (min, max) = bounds_of(key);
        for descriptor in registry().all() {
            for accepted in [min, min + 1, max - 1, max] {
                validate_overlay_config(descriptor, &one(key, Variant::Int(accepted)))
                    .unwrap_or_else(|e| panic!("{} refused {accepted}: {e}", descriptor.id()));
            }
        }
    }

    #[rstest]
    fn rejects_out_of_bounds(
        #[values(
            DESIGN_WIDTH,
            DESIGN_HEIGHT,
            MARGIN_TOP,
            MARGIN_RIGHT,
            MARGIN_BOTTOM,
            MARGIN_LEFT
        )]
        key: &str,
    ) {
        let (min, max) = bounds_of(key);
        for descriptor in registry().all() {
            for rejected in [min - 1, max + 1, i64::MIN, i64::MAX] {
                let err = validate_overlay_config(descriptor, &one(key, Variant::Int(rejected)))
                    .expect_err("a value outside the supported range must be refused");

                assert!(
                    matches!(&err, OverlayError::OutOfRange { key: k, .. } if k == key),
                    "{} answered {rejected} with {err:?}",
                    descriptor.id()
                );
            }
        }
    }

    #[rstest]
    #[case::below_min(MARGIN_MIN_PERCENT - 1, 0)]
    #[case::at_min(MARGIN_MIN_PERCENT, 0)]
    #[case::above_min(MARGIN_MIN_PERCENT + 1, 1)]
    #[case::below_max(MARGIN_MAX_PERCENT - 1, 44)]
    #[case::at_max(MARGIN_MAX_PERCENT, 45)]
    #[case::above_max(MARGIN_MAX_PERCENT + 1, 45)]
    #[case::i64_min(i64::MIN, 0)]
    #[case::i64_max(i64::MAX, 45)]
    fn preview_clamps_margin(#[case] stored: i64, #[case] expected: u32) {
        let margins = with_kind(ALERT_KIND, |descriptor| {
            descriptor
                .preview(
                    &effective_overlay_config(descriptor, &one(MARGIN_TOP, Variant::Int(stored))),
                    forge_types::NamesLanguage::En,
                )
                .margins
        });

        assert_eq!(margins.top, expected);
    }

    #[rstest]
    #[case::below_min(DESIGN_SIZE_MIN_PX - 1, 40)]
    #[case::at_min(DESIGN_SIZE_MIN_PX, 40)]
    #[case::at_max(DESIGN_SIZE_MAX_PX, 7680)]
    #[case::above_max(DESIGN_SIZE_MAX_PX + 1, 7680)]
    #[case::zero(0, 40)]
    #[case::i64_max(i64::MAX, 7680)]
    fn preview_clamps_design_size(#[case] stored: i64, #[case] expected: u32) {
        let canvas = with_kind(TICKER_KIND, |descriptor| {
            descriptor
                .preview(
                    &effective_overlay_config(descriptor, &one(DESIGN_WIDTH, Variant::Int(stored))),
                    forge_types::NamesLanguage::En,
                )
                .canvas
        });

        assert_eq!(canvas.width, expected);
    }

    #[rstest]
    fn every_look_offers_box_fields(
        #[values(
            DESIGN_WIDTH,
            DESIGN_HEIGHT,
            MARGIN_TOP,
            MARGIN_RIGHT,
            MARGIN_BOTTOM,
            MARGIN_LEFT
        )]
        key: &str,
    ) {
        for descriptor in registry().all() {
            assert!(offers(descriptor, key), "{}", descriptor.id());
        }
    }

    #[rstest]
    fn boxed_look_offers_no_position(
        #[values(ALERT_KIND, CARD_KIND, TICKER_KIND, GOAL_KIND, LATEST_KIND)] kind_id: &str,
    ) {
        with_kind(kind_id, |descriptor| {
            assert_eq!(
                (
                    offers(descriptor, POSITION),
                    descriptor.default_config().contains_key(POSITION)
                ),
                (false, false)
            );
        });
    }

    #[rstest]
    fn edge_look_offers_top_and_bottom(#[values(CHAT_KIND, FRAME_KIND)] kind_id: &str) {
        with_kind(kind_id, |descriptor| {
            assert_eq!(position_options(descriptor), Some(&["top", "bottom"][..]));
        });
    }

    #[rstest]
    fn edge_look_defaults_to_bottom(#[values(CHAT_KIND, FRAME_KIND)] kind_id: &str) {
        with_kind(kind_id, |descriptor| {
            assert_eq!(
                descriptor.default_config().get(POSITION),
                Some(&text("bottom"))
            );
        });
    }
}

#[rstest]
#[case::min_width_max_height(DesignSize {
    width: 40,
    height: 7680,
})]
#[case::ticker(DesignSize {
    width: 1920,
    height: 96,
})]
fn design_size_round_trips_through_config(#[case] size: DesignSize) {
    let mut config = OverlayConfig::new();
    size.write_into(&mut config);

    assert_eq!(
        DesignSize::read(&config, DesignSize::BROWSER_SOURCE_DEFAULT),
        size
    );
}

#[test]
fn content_margins_round_trip_through_config() {
    let margins = ContentMargins {
        top: 30,
        right: 15,
        bottom: 0,
        left: 45,
    };
    let mut config = OverlayConfig::new();
    margins.write_into(&mut config);

    assert_eq!(ContentMargins::read(&config, ContentMargins::NONE), margins);
}
