#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common;
use crate::common::{
    ALERT_KIND, CHAT_KIND, FRAME_KIND, GOAL_KIND, TICKER_KIND, registry, with_kind,
};

use std::collections::BTreeSet;

use forge_overlay::config::{
    CARD_MAX_HEIGHT, CARD_MAX_WIDTH, CARD_MIN_HEIGHT, CARD_MIN_WIDTH, CARD_SIZE_MAX_PX,
    TEXT_OVERFLOW, TEXT_OVERFLOW_ELLIPSIS, TEXT_OVERFLOW_WRAP,
};
use forge_overlay::{
    OverlayConfig, OverlayKindDescriptor, OverlayMedia, PreviewCard, PreviewComposition,
    PreviewTextOverflow, config_document, effective_overlay_config, validate_overlay_config,
};
use forge_registry::FormField;
use forge_types::{NamesLanguage, Variant};
use rstest::rstest;
use serde_json::Value;

const UNBOUNDED: PreviewCard = PreviewCard {
    min_width: 0,
    min_height: 0,
    max_width: None,
    max_height: None,
    overflow: PreviewTextOverflow::Wrap,
};

fn stored(entries: &[(&str, Variant)]) -> OverlayConfig {
    entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

fn composition(kind_id: &str, config: OverlayConfig) -> PreviewComposition {
    with_kind(kind_id, |descriptor| {
        descriptor.preview(
            &effective_overlay_config(descriptor, &config),
            NamesLanguage::En,
        )
    })
}

fn card(config: OverlayConfig) -> PreviewCard {
    composition(ALERT_KIND, config)
        .card
        .expect("an alert draws a card")
}

fn maxima(width: i64, height: i64) -> OverlayConfig {
    stored(&[
        (CARD_MAX_WIDTH, Variant::Int(width)),
        (CARD_MAX_HEIGHT, Variant::Int(height)),
    ])
}

fn pixels(value: i64) -> u32 {
    u32::try_from(value).expect("a pixel count")
}

fn card_bounds_table(behavior: &str) -> &str {
    let opening = "var CARD_BOUNDS = [";
    let start = behavior
        .find(opening)
        .expect("the script declares its card bounds table")
        + opening.len();
    let rest = &behavior[start..];
    &rest[..rest.find("];").expect("the card bounds table is closed")]
}

fn quoted_after(source: &str, marker: &str) -> Vec<String> {
    source
        .match_indices(marker)
        .filter_map(|(at, _)| {
            let rest = &source[at + marker.len()..];
            rest.find('"').map(|end| rest[..end].to_owned())
        })
        .collect()
}

fn offered_keys(descriptor: &dyn OverlayKindDescriptor) -> BTreeSet<&'static str> {
    descriptor
        .config_fields()
        .iter()
        .flat_map(|sectioned| match &sectioned.field {
            FormField::Optional { key, inner, .. } => vec![*key, inner.key()],
            field => vec![field.key()],
        })
        .collect()
}

fn alert_assets() -> (&'static str, &'static str) {
    with_kind(ALERT_KIND, |descriptor| {
        let assets = descriptor.page_assets();
        (assets.behavior, assets.style)
    })
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

mod preview {
    use super::*;

    #[test]
    fn untouched_alert_card_is_unbounded() {
        assert_eq!(card(OverlayConfig::new()), UNBOUNDED);
    }

    #[rstest]
    #[case::width_only(500, 0, (Some(500), None))]
    #[case::height_only(0, 300, (None, Some(300)))]
    fn positive_maximum_caps_only_its_axis(
        #[case] width: i64,
        #[case] height: i64,
        #[case] expected: (Option<u32>, Option<u32>),
    ) {
        let card = card(maxima(width, height));

        assert_eq!((card.max_width, card.max_height), expected);
    }

    #[rstest]
    #[case::absent(None)]
    #[case::zero(Some(Variant::Int(0)))]
    #[case::negative(Some(Variant::Int(-1)))]
    #[case::i64_min(Some(Variant::Int(i64::MIN)))]
    #[case::text(Some(text("wide")))]
    #[case::bool(Some(Variant::Bool(true)))]
    fn leaves_axis_uncapped_for_maximum(#[case] maximum: Option<Variant>) {
        let config = maximum.map_or_else(OverlayConfig::new, |value| {
            stored(&[(CARD_MAX_WIDTH, value.clone()), (CARD_MAX_HEIGHT, value)])
        });

        let card = card(config);

        assert_eq!((card.max_width, card.max_height), (None, None));
    }

    #[rstest]
    #[case::one(1, 1)]
    #[case::two(2, 2)]
    #[case::max_minus_one(CARD_SIZE_MAX_PX - 1, CARD_SIZE_MAX_PX - 1)]
    #[case::max(CARD_SIZE_MAX_PX, CARD_SIZE_MAX_PX)]
    #[case::max_plus_one(CARD_SIZE_MAX_PX + 1, CARD_SIZE_MAX_PX)]
    #[case::i64_max(i64::MAX, CARD_SIZE_MAX_PX)]
    fn clamps_maximum_to_form_range(#[case] maximum: i64, #[case] expected: i64) {
        let card = card(maxima(maximum, maximum));

        assert_eq!(
            (card.max_width, card.max_height),
            (Some(pixels(expected)), Some(pixels(expected)))
        );
    }

    #[rstest]
    #[case::i64_min(Variant::Int(i64::MIN), 0)]
    #[case::negative(Variant::Int(-1), 0)]
    #[case::zero(Variant::Int(0), 0)]
    #[case::one(Variant::Int(1), 1)]
    #[case::max(Variant::Int(CARD_SIZE_MAX_PX), CARD_SIZE_MAX_PX)]
    #[case::max_plus_one(Variant::Int(CARD_SIZE_MAX_PX + 1), CARD_SIZE_MAX_PX)]
    #[case::text(text("wide"), 0)]
    #[case::bool(Variant::Bool(true), 0)]
    fn clamps_minimum_to_form_range(#[case] minimum: Variant, #[case] expected: i64) {
        let card = card(stored(&[
            (CARD_MIN_WIDTH, minimum.clone()),
            (CARD_MIN_HEIGHT, minimum),
        ]));

        assert_eq!(
            (card.min_width, card.min_height),
            (pixels(expected), pixels(expected))
        );
    }

    #[rstest]
    #[case::ellipsis(text(TEXT_OVERFLOW_ELLIPSIS), PreviewTextOverflow::Ellipsis)]
    #[case::wrap(text(TEXT_OVERFLOW_WRAP), PreviewTextOverflow::Wrap)]
    #[case::uppercase_ellipsis(text("ELLIPSIS"), PreviewTextOverflow::Wrap)]
    #[case::clip(text("clip"), PreviewTextOverflow::Wrap)]
    #[case::empty(text(""), PreviewTextOverflow::Wrap)]
    #[case::int(Variant::Int(1), PreviewTextOverflow::Wrap)]
    fn text_overflow_for(#[case] value: Variant, #[case] expected: PreviewTextOverflow) {
        assert_eq!(card(stored(&[(TEXT_OVERFLOW, value)])).overflow, expected);
    }

    #[rstest]
    #[case::chat(CHAT_KIND)]
    #[case::frame(FRAME_KIND)]
    #[case::goal(GOAL_KIND)]
    #[case::ticker(TICKER_KIND)]
    fn no_card_for_non_card_look(#[case] kind_id: &str) {
        let bounded = stored(&[
            (CARD_MIN_WIDTH, Variant::Int(300)),
            (CARD_MAX_WIDTH, Variant::Int(500)),
            (TEXT_OVERFLOW, text(TEXT_OVERFLOW_ELLIPSIS)),
        ]);

        assert_eq!(composition(kind_id, bounded).card, None);
    }
}

mod config_document {
    use super::*;

    #[test]
    fn untouched_alert_sends_zero_bounds_and_wrap() {
        let reg = registry();
        let descriptor = reg.get(ALERT_KIND).expect("the alert kind ships");
        let mut instance = common::sub_alert_instance(ALERT_KIND);
        instance.config = OverlayConfig::new();
        instance.media = OverlayMedia::default();
        let document = config_document(&instance, descriptor).expect("the config document builds");
        let config =
            serde_json::from_str::<Value>(&document).expect("valid JSON")["config"].clone();

        assert_eq!(
            [
                CARD_MIN_WIDTH,
                CARD_MIN_HEIGHT,
                CARD_MAX_WIDTH,
                CARD_MAX_HEIGHT,
                TEXT_OVERFLOW,
            ]
            .map(|key| config[key].clone()),
            [
                Value::from(0),
                Value::from(0),
                Value::from(0),
                Value::from(0),
                Value::from(TEXT_OVERFLOW_WRAP),
            ]
        );
    }
}

mod form {
    use super::*;

    fn accepts(key: &str, value: i64) -> bool {
        let reg = registry();
        let descriptor = reg.get(ALERT_KIND).expect("the alert kind ships");
        validate_overlay_config(descriptor, &stored(&[(key, Variant::Int(value))])).is_ok()
    }

    #[rstest]
    fn bound_accepts_zero_to_max(
        #[values(CARD_MIN_WIDTH, CARD_MIN_HEIGHT, CARD_MAX_WIDTH, CARD_MAX_HEIGHT)] key: &str,
        #[values(0, 1, CARD_SIZE_MAX_PX)] value: i64,
    ) {
        assert!(accepts(key, value));
    }

    #[rstest]
    fn bound_rejects_one_past_range(
        #[values(CARD_MIN_WIDTH, CARD_MIN_HEIGHT, CARD_MAX_WIDTH, CARD_MAX_HEIGHT)] key: &str,
        #[values(-1, CARD_SIZE_MAX_PX + 1)] value: i64,
    ) {
        assert!(!accepts(key, value));
    }

    #[test]
    fn rejects_unoffered_text_overflow() {
        let reg = registry();
        let descriptor = reg.get(ALERT_KIND).expect("the alert kind ships");
        let config = stored(&[(TEXT_OVERFLOW, text("clip"))]);

        assert!(validate_overlay_config(descriptor, &config).is_err());
    }
}

mod script {
    use super::*;

    fn read_keys(behavior: &str) -> BTreeSet<String> {
        let table = card_bounds_table(behavior);
        quoted_after(table, "key: \"")
            .into_iter()
            .chain(quoted_after(table, "limitedBy: \""))
            .collect()
    }

    #[test]
    fn sizes_card_from_four_bounds() {
        let (behavior, _) = alert_assets();

        assert_eq!(
            read_keys(behavior),
            [
                CARD_MIN_WIDTH,
                CARD_MIN_HEIGHT,
                CARD_MAX_WIDTH,
                CARD_MAX_HEIGHT,
            ]
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
        );
    }

    #[test]
    fn reads_only_offered_bounds() {
        with_kind(ALERT_KIND, |descriptor| {
            let offered = offered_keys(descriptor);

            for key in read_keys(descriptor.page_assets().behavior) {
                assert!(offered.contains(key.as_str()), "{key}");
            }
        });
    }

    #[test]
    fn compares_overflow_against_stored_choice() {
        let (behavior, _) = alert_assets();

        assert!(behavior.contains(&format!(
            "var TEXT_OVERFLOW_ELLIPSIS = \"{TEXT_OVERFLOW_ELLIPSIS}\";"
        )));
    }
}

mod style {
    use super::*;

    #[test]
    fn unset_property_falls_back_to_no_bound() {
        let (behavior, style) = alert_assets();
        let properties = quoted_after(card_bounds_table(behavior), "property: \"");

        assert!(
            !properties.is_empty(),
            "the script names its card properties"
        );
        for property in &properties {
            let no_bound = if property.starts_with("--card-max-") {
                "100%"
            } else {
                "0px"
            };
            assert!(
                style.contains(&format!("var({property}, {no_bound})")),
                "{property} does not fall back to {no_bound}"
            );
        }
    }

    #[test]
    fn text_cut_class_has_rule() {
        let (behavior, style) = alert_assets();
        let classes = quoted_after(behavior, "TEXT_CUT_CLASS = \"");

        assert!(
            !classes.is_empty(),
            "the script declares its text-cut class"
        );
        for class in &classes {
            assert!(style.contains(&format!("#stage.{class} ")), "{class}");
        }
    }
}
