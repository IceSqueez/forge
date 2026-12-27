#![expect(clippy::panic, reason = "test fixtures assert directly")]
use crate::common::{
    ALERT_KIND, CARD_KIND, CHAT_KIND, FRAME_KIND, GOAL_KIND, LATEST_KIND, TICKER_KIND, registry,
};

use std::collections::BTreeSet;

use forge_overlay::PreviewAccent;
use forge_overlay::config::{BORDER_COLOR, MAIN_TEXT_COLOR, TEXT_COLOR};
use forge_types::Variant;
use rstest::rstest;

use forge_overlay::metrics::{
    ALERT, AlertMetrics, BORDER_COLOR_PROPERTY, CHAT, ChatMetrics, FRAME, FrameMetrics, GOAL,
    GoalMetrics, LATEST, LatestMetrics, MAIN_TEXT_COLOR_PROPERTY, TEXT_COLOR_PROPERTY,
    TEXT_SCALE_PROPERTY, TICKER, TickerMetrics,
};

fn scaled_multiplicands(style: &str) -> Vec<f32> {
    let opening = "calc(";
    let suffix = format!("px * var({TEXT_SCALE_PROPERTY}))");
    let mut found: Vec<f32> = style
        .match_indices(opening)
        .filter_map(|(at, _)| {
            let rest = &style[at + opening.len()..];
            let end = rest.find(&suffix)?;
            rest[..end].parse::<f32>().ok()
        })
        .collect();
    found.sort_by(f32::total_cmp);
    found
}

fn rule_block(style: &str, selector: &str) -> String {
    let opening = format!("\n{selector} {{");
    let start = style
        .find(&opening)
        .unwrap_or_else(|| panic!("the stylesheet has no '{selector}' rule"))
        + opening.len();
    let rest = &style[start..];
    let end = rest
        .find('}')
        .unwrap_or_else(|| panic!("the '{selector}' rule is never closed"));
    rest[..end].to_owned()
}

fn standalone_rule(style: &str, selector: &str) -> String {
    let opening = format!("{selector} {{");
    let start = style
        .match_indices(&opening)
        .map(|(at, _)| at)
        .find(|&at| at == 0 || style[..at].ends_with("\n\n"))
        .unwrap_or_else(|| panic!("the stylesheet has no standalone '{selector}' rule"))
        + opening.len();
    let rest = &style[start..];
    let end = rest
        .find('}')
        .unwrap_or_else(|| panic!("the '{selector}' rule is never closed"));
    rest[..end].to_owned()
}

fn stylesheet(kind_id: &str) -> &'static str {
    registry()
        .get(kind_id)
        .unwrap_or_else(|| panic!("{kind_id} has a style guard but no registered kind"))
        .page_assets()
        .style
}

fn declaration_value(style: &str, selector: &str, property: &str) -> String {
    let block = rule_block(style, selector);
    let opening = format!("\n  {property}: ");
    let start = block
        .find(&opening)
        .unwrap_or_else(|| panic!("'{selector}' declares no '{property}'"))
        + opening.len();
    let rest = &block[start..];
    let end = rest
        .find(';')
        .unwrap_or_else(|| panic!("'{selector} {{ {property}' is never terminated"));
    rest[..end].to_owned()
}

fn assert_painted_with(kind_id: &str, selector: &str, property: &str, ink: &str, other: &str) {
    let value = declaration_value(stylesheet(kind_id), selector, property);

    assert!(
        value.contains(&format!("var({ink})")) && !value.contains(&format!("var({other})")),
        "{value}"
    );
}

mod guard {
    use super::*;

    #[test]
    fn declares_metrics() {
        for guard in registry().style_guards() {
            assert!(!guard.declarations.is_empty(), "{}", guard.kind_id);
        }
    }

    #[test]
    fn declarations_appear_in_stylesheet() {
        for guard in registry().style_guards() {
            let style = stylesheet(&guard.kind_id);

            for declaration in &guard.declarations {
                assert!(
                    style.contains(declaration.as_str()),
                    "{} {declaration}",
                    guard.kind_id
                );
            }
        }
    }

    #[rstest]
    #[case::alert(ALERT_KIND, AlertMetrics { gap: ALERT.gap + 0.5, ..ALERT }.declarations())]
    #[case::chat(
        CHAT_KIND,
        ChatMetrics { row_radius: CHAT.row_radius + 0.5, ..CHAT }.declarations()
    )]
    #[case::frame(FRAME_KIND, FrameMetrics { inset: FRAME.inset + 0.5, ..FRAME }.declarations())]
    #[case::goal(
        GOAL_KIND,
        GoalMetrics { track_height: GOAL.track_height + 0.5, ..GOAL }.declarations()
    )]
    #[case::latest(
        LATEST_KIND,
        LatestMetrics { subline_margin: LATEST.subline_margin + 0.5, ..LATEST }.declarations()
    )]
    #[case::ticker(
        TICKER_KIND,
        TickerMetrics { mark_width: TICKER.mark_width + 0.5, ..TICKER }.declarations()
    )]
    fn detects_drifted_metric(#[case] kind_id: &str, #[case] drifted: Vec<String>) {
        let style = stylesheet(kind_id);

        assert!(
            drifted
                .iter()
                .any(|declaration| !style.contains(declaration.as_str()))
        );
    }

    #[test]
    fn present_iff_visual_page() {
        let reg = registry();
        let guards = reg.style_guards();
        let guarded: BTreeSet<&str> = guards.iter().map(|guard| guard.kind_id.as_str()).collect();
        let drawing: BTreeSet<&str> = reg
            .all()
            .filter(|descriptor| descriptor.has_visual_page())
            .map(|descriptor| descriptor.id())
            .collect();

        assert_eq!(guarded, drawing);
    }
}

mod icon_box {
    use super::*;

    #[test]
    fn states_guarded_height() {
        let icon_height = ALERT
            .declarations()
            .into_iter()
            .find(|declaration| declaration.starts_with("height:"))
            .unwrap_or_else(|| panic!("the alert guard states the icon box height"));

        assert!(rule_block(stylesheet(ALERT_KIND), ".icon").contains(&icon_height));
    }

    #[test]
    fn keeps_square_aspect() {
        assert!(rule_block(stylesheet(ALERT_KIND), ".icon").contains("aspect-ratio: 1;"));
    }
}

mod ink {
    use super::*;

    #[rstest]
    #[case::alert(ALERT_KIND, ".headline")]
    #[case::chat(CHAT_KIND, ".message")]
    #[case::frame(FRAME_KIND, ".headline")]
    #[case::goal(GOAL_KIND, ".label")]
    #[case::latest(LATEST_KIND, ".headline")]
    #[case::ticker(TICKER_KIND, ".headline")]
    fn main_text_uses_main_text_color(#[case] kind_id: &str, #[case] selector: &str) {
        assert_painted_with(
            kind_id,
            selector,
            "color",
            MAIN_TEXT_COLOR_PROPERTY,
            TEXT_COLOR_PROPERTY,
        );
    }

    #[rstest]
    #[case::alert(ALERT_KIND, ".subline")]
    #[case::chat(CHAT_KIND, ".badges")]
    #[case::frame(FRAME_KIND, ".subline")]
    #[case::goal(GOAL_KIND, ".figure")]
    #[case::latest(LATEST_KIND, ".label")]
    #[case::ticker(TICKER_KIND, ".subline")]
    fn text_uses_text_color(#[case] kind_id: &str, #[case] selector: &str) {
        assert_painted_with(
            kind_id,
            selector,
            "color",
            TEXT_COLOR_PROPERTY,
            BORDER_COLOR_PROPERTY,
        );
    }

    #[rstest]
    #[case::alert_stage(ALERT_KIND, "#stage", "border")]
    #[case::alert_tinted_icon(ALERT_KIND, ".icon.tinted", "background-color")]
    #[case::chat_event(CHAT_KIND, ".event", "background")]
    #[case::chat_event_row(CHAT_KIND, ".row.event-row", "box-shadow")]
    #[case::frame_stage(FRAME_KIND, "#stage", "border")]
    #[case::frame_corner(FRAME_KIND, ".corner", "border")]
    #[case::goal_stage(GOAL_KIND, "#stage", "border")]
    #[case::goal_fill(GOAL_KIND, ".fill", "background")]
    #[case::latest_stage(LATEST_KIND, "#stage", "border")]
    #[case::latest_icon(LATEST_KIND, ".icon", "color")]
    #[case::ticker_top(TICKER_KIND, "#stage", "border-top")]
    #[case::ticker_bottom(TICKER_KIND, "#stage", "border-bottom")]
    #[case::ticker_mark(TICKER_KIND, ".mark", "background")]
    fn edges_use_border_color(
        #[case] kind_id: &str,
        #[case] selector: &str,
        #[case] property: &str,
    ) {
        assert_painted_with(
            kind_id,
            selector,
            property,
            BORDER_COLOR_PROPERTY,
            TEXT_COLOR_PROPERTY,
        );
    }

    #[rstest]
    fn root_color_matches_default(
        #[values(
            ALERT_KIND,
            CARD_KIND,
            CHAT_KIND,
            FRAME_KIND,
            GOAL_KIND,
            LATEST_KIND,
            TICKER_KIND
        )]
        kind_id: &str,
        #[values(
            (MAIN_TEXT_COLOR, MAIN_TEXT_COLOR_PROPERTY),
            (TEXT_COLOR, TEXT_COLOR_PROPERTY),
            (BORDER_COLOR, BORDER_COLOR_PROPERTY)
        )]
        pairing: (&str, &str),
    ) {
        let (key, property) = pairing;
        let reg = registry();
        let defaults = reg
            .get(kind_id)
            .unwrap_or_else(|| panic!("{kind_id} is registered"))
            .default_config();
        let stored = defaults
            .get(key)
            .and_then(Variant::as_str)
            .unwrap_or_default();
        let [red, green, blue] = PreviewAccent::from_stored(stored).channels();
        let root = format!("\n{}", stylesheet(kind_id));

        assert_eq!(
            declaration_value(&root, ":root", property),
            format!("#{red:02x}{green:02x}{blue:02x}")
        );
    }

    fn main_ink() -> String {
        format!("color: var({MAIN_TEXT_COLOR_PROPERTY});")
    }

    fn preview_inks() -> Vec<(&'static str, &'static str, String)> {
        vec![
            (CHAT_KIND, ".author", "color: #fff;".to_owned()),
            (
                GOAL_KIND,
                ".track",
                "background: rgba(255, 255, 255, 0.14);".to_owned(),
            ),
            (
                GOAL_KIND,
                ".sep",
                "color: rgba(255, 255, 255, 0.5);".to_owned(),
            ),
            (
                LATEST_KIND,
                ".subline",
                "color: rgba(255, 255, 255, 0.7);".to_owned(),
            ),
            (ALERT_KIND, ".headline", main_ink()),
            (CHAT_KIND, ".message", main_ink()),
            (FRAME_KIND, ".headline", main_ink()),
            (GOAL_KIND, ".label", main_ink()),
            (LATEST_KIND, ".headline", main_ink()),
            (TICKER_KIND, ".headline", main_ink()),
        ]
    }

    #[test]
    fn fixed_ink_in_rule() {
        for (kind_id, selector, declaration) in preview_inks() {
            assert!(
                rule_block(stylesheet(kind_id), selector).contains(&declaration),
                "{kind_id} {selector} {declaration}"
            );
        }
    }

    #[test]
    fn fixed_ink_guarded() {
        let guards = registry().style_guards();

        for (kind_id, selector, declaration) in preview_inks() {
            assert!(
                guards
                    .iter()
                    .any(|guard| guard.kind_id == kind_id
                        && guard.declarations.contains(&declaration)),
                "{kind_id} {selector} {declaration}"
            );
        }
    }
}

#[rstest]
#[case::alert(ALERT_KIND, &[12.0, 13.0, 14.0, 16.0, 20.0, 22.0, 26.0])]
#[case::card(CARD_KIND, &[12.0, 13.0, 14.0, 16.0, 20.0, 22.0, 26.0])]
#[case::chat(
    CHAT_KIND,
    &[
        1.0, 3.0, 3.0, 4.0, 6.0, 6.0, 6.0, 6.0, 8.0, 10.0, 11.0, 11.0, 13.0, 13.0, 18.0, 18.0,
        18.0, 18.0, 24.0,
    ]
)]
#[case::frame(FRAME_KIND, &[-13.0, -13.0, 3.0, 8.0, 11.0, 13.0, 14.0, 16.0])]
#[case::goal(GOAL_KIND, &[4.0, 8.0, 10.0, 12.0, 12.0, 14.0, 14.0, 18.0])]
#[case::latest(
    LATEST_KIND,
    &[4.0, 10.0, 12.0, 13.0, 14.0, 14.0, 15.0, 20.0, 20.0, 26.0, 26.0]
)]
#[case::ticker(TICKER_KIND, &[3.0, 6.0, 10.0, 12.0, 13.0, 14.0, 19.0, 22.0, 26.0])]
fn scaled_numbers_match_original(#[case] kind_id: &str, #[case] expected: &[f32]) {
    assert_eq!(scaled_multiplicands(stylesheet(kind_id)), expected);
}

mod text_fit {
    use super::*;

    #[test]
    fn width_bound_kinds_have_containment_rule() {
        let reg = registry();
        let widthful: BTreeSet<&str> = reg
            .all()
            .filter(|descriptor| {
                descriptor
                    .sizing()
                    .is_some_and(|sizing| sizing.width.is_some())
            })
            .map(|descriptor| descriptor.id())
            .collect();

        assert_eq!(
            widthful,
            BTreeSet::from([
                ALERT_KIND,
                CARD_KIND,
                CHAT_KIND,
                GOAL_KIND,
                LATEST_KIND,
                TICKER_KIND
            ])
        );
    }

    #[rstest]
    #[case::alert_body(ALERT_KIND, ".body")]
    #[case::card_body(CARD_KIND, ".body")]
    #[case::chat_author(CHAT_KIND, ".author")]
    #[case::chat_message(CHAT_KIND, ".message")]
    #[case::goal_label(GOAL_KIND, ".label")]
    #[case::goal_figure(GOAL_KIND, ".figure")]
    fn wrapping_selector_breaks_long_words(#[case] kind_id: &str, #[case] selector: &str) {
        let block = rule_block(stylesheet(kind_id), selector);

        assert_eq!(
            (
                block.contains("min-width: 0;"),
                block.contains("overflow-wrap: anywhere;"),
                block.contains("white-space: nowrap;")
            ),
            (true, true, false)
        );
    }

    #[rstest]
    #[case::latest(LATEST_KIND, ".value")]
    #[case::ticker(TICKER_KIND, ".body")]
    fn single_line_selector_ellipsizes(#[case] kind_id: &str, #[case] selector: &str) {
        let block = rule_block(stylesheet(kind_id), selector);

        for declaration in [
            "min-width: 0;",
            "overflow: hidden;",
            "text-overflow: ellipsis;",
        ] {
            assert!(block.contains(declaration), "{declaration}");
        }
    }
}

#[test]
fn root_clips_at_box() {
    for descriptor in registry().all() {
        let root = standalone_rule(stylesheet(descriptor.id()), "html,\nbody");

        for declaration in ["width: 100%;", "height: 100%;", "overflow: hidden;"] {
            assert!(
                root.contains(declaration),
                "{} {declaration}",
                descriptor.id()
            );
        }
    }
}

#[test]
fn body_uses_border_box() {
    for descriptor in registry().all() {
        assert!(
            standalone_rule(stylesheet(descriptor.id()), "body")
                .contains("box-sizing: border-box;"),
            "{}",
            descriptor.id()
        );
    }
}

#[rstest]
#[case::alert(ALERT_KIND, false)]
#[case::goal(GOAL_KIND, false)]
#[case::latest(LATEST_KIND, false)]
#[case::ticker(TICKER_KIND, false)]
#[case::chat(CHAT_KIND, true)]
#[case::frame(FRAME_KIND, true)]
fn reads_position(#[case] kind_id: &str, #[case] reads: bool) {
    assert_eq!(stylesheet(kind_id).contains("data-position"), reads);
}
