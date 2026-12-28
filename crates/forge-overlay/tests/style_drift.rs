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

    #[test]
    fn detects_drifted_metric() {
        let cases: [(&str, Vec<String>); 6] = [
            (
                ALERT_KIND,
                AlertMetrics {
                    gap: ALERT.gap + 0.5,
                    ..ALERT
                }
                .declarations(),
            ),
            (
                CHAT_KIND,
                ChatMetrics {
                    row_radius: CHAT.row_radius + 0.5,
                    ..CHAT
                }
                .declarations(),
            ),
            (
                FRAME_KIND,
                FrameMetrics {
                    inset: FRAME.inset + 0.5,
                    ..FRAME
                }
                .declarations(),
            ),
            (
                GOAL_KIND,
                GoalMetrics {
                    track_height: GOAL.track_height + 0.5,
                    ..GOAL
                }
                .declarations(),
            ),
            (
                LATEST_KIND,
                LatestMetrics {
                    subline_margin: LATEST.subline_margin + 0.5,
                    ..LATEST
                }
                .declarations(),
            ),
            (
                TICKER_KIND,
                TickerMetrics {
                    mark_width: TICKER.mark_width + 0.5,
                    ..TICKER
                }
                .declarations(),
            ),
        ];
        for (kind_id, drifted) in cases {
            let style = stylesheet(kind_id);

            assert!(
                drifted
                    .iter()
                    .any(|declaration| !style.contains(declaration.as_str()))
            );
        }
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

    #[test]
    fn main_text_uses_main_text_color() {
        let cases: [(&str, &str); 6] = [
            (ALERT_KIND, ".headline"),
            (CHAT_KIND, ".message"),
            (FRAME_KIND, ".headline"),
            (GOAL_KIND, ".label"),
            (LATEST_KIND, ".headline"),
            (TICKER_KIND, ".headline"),
        ];
        for (kind_id, selector) in cases {
            assert_painted_with(
                kind_id,
                selector,
                "color",
                MAIN_TEXT_COLOR_PROPERTY,
                TEXT_COLOR_PROPERTY,
            );
        }
    }

    #[test]
    fn text_uses_text_color() {
        let cases: [(&str, &str); 6] = [
            (ALERT_KIND, ".subline"),
            (CHAT_KIND, ".badges"),
            (FRAME_KIND, ".subline"),
            (GOAL_KIND, ".figure"),
            (LATEST_KIND, ".label"),
            (TICKER_KIND, ".subline"),
        ];
        for (kind_id, selector) in cases {
            assert_painted_with(
                kind_id,
                selector,
                "color",
                TEXT_COLOR_PROPERTY,
                BORDER_COLOR_PROPERTY,
            );
        }
    }

    #[test]
    fn edges_use_border_color() {
        let cases: [(&str, &str, &str); 13] = [
            (ALERT_KIND, "#stage", "border"),
            (ALERT_KIND, ".icon.tinted", "background-color"),
            (CHAT_KIND, ".event", "background"),
            (CHAT_KIND, ".row.event-row", "box-shadow"),
            (FRAME_KIND, "#stage", "border"),
            (FRAME_KIND, ".corner", "border"),
            (GOAL_KIND, "#stage", "border"),
            (GOAL_KIND, ".fill", "background"),
            (LATEST_KIND, "#stage", "border"),
            (LATEST_KIND, ".icon", "color"),
            (TICKER_KIND, "#stage", "border-top"),
            (TICKER_KIND, "#stage", "border-bottom"),
            (TICKER_KIND, ".mark", "background"),
        ];
        for (kind_id, selector, property) in cases {
            assert_painted_with(
                kind_id,
                selector,
                property,
                BORDER_COLOR_PROPERTY,
                TEXT_COLOR_PROPERTY,
            );
        }
    }

    #[test]
    fn root_color_matches_default() {
        let reg = registry();
        for kind_id in [
            ALERT_KIND,
            CARD_KIND,
            CHAT_KIND,
            FRAME_KIND,
            GOAL_KIND,
            LATEST_KIND,
            TICKER_KIND,
        ] {
            let defaults = reg
                .get(kind_id)
                .unwrap_or_else(|| panic!("{kind_id} is registered"))
                .default_config();
            let root = format!("\n{}", stylesheet(kind_id));
            for (key, property) in [
                (MAIN_TEXT_COLOR, MAIN_TEXT_COLOR_PROPERTY),
                (TEXT_COLOR, TEXT_COLOR_PROPERTY),
                (BORDER_COLOR, BORDER_COLOR_PROPERTY),
            ] {
                let stored = defaults
                    .get(key)
                    .and_then(Variant::as_str)
                    .unwrap_or_default();
                let [red, green, blue] = PreviewAccent::from_stored(stored).channels();

                assert_eq!(
                    declaration_value(&root, ":root", property),
                    format!("#{red:02x}{green:02x}{blue:02x}"),
                    "{kind_id} {key}"
                );
            }
        }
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

#[test]
fn scaled_numbers_match_original() {
    let cases: [(&str, &[f32]); 7] = [
        (ALERT_KIND, &[12.0, 13.0, 14.0, 16.0, 20.0, 22.0, 26.0]),
        (CARD_KIND, &[12.0, 13.0, 14.0, 16.0, 20.0, 22.0, 26.0]),
        (
            CHAT_KIND,
            &[
                1.0, 3.0, 3.0, 4.0, 6.0, 6.0, 6.0, 6.0, 8.0, 10.0, 11.0, 11.0, 13.0, 13.0, 18.0,
                18.0, 18.0, 18.0, 24.0,
            ],
        ),
        (
            FRAME_KIND,
            &[-13.0, -13.0, 3.0, 8.0, 11.0, 13.0, 14.0, 16.0],
        ),
        (GOAL_KIND, &[4.0, 8.0, 10.0, 12.0, 12.0, 14.0, 14.0, 18.0]),
        (
            LATEST_KIND,
            &[
                4.0, 10.0, 12.0, 13.0, 14.0, 14.0, 15.0, 20.0, 20.0, 26.0, 26.0,
            ],
        ),
        (
            TICKER_KIND,
            &[3.0, 6.0, 10.0, 12.0, 13.0, 14.0, 19.0, 22.0, 26.0],
        ),
    ];
    for (kind_id, expected) in cases {
        assert_eq!(scaled_multiplicands(stylesheet(kind_id)), expected);
    }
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

    #[test]
    fn wrapping_selector_breaks_long_words() {
        let cases: [(&str, &str); 6] = [
            (ALERT_KIND, ".body"),
            (CARD_KIND, ".body"),
            (CHAT_KIND, ".author"),
            (CHAT_KIND, ".message"),
            (GOAL_KIND, ".label"),
            (GOAL_KIND, ".figure"),
        ];
        for (kind_id, selector) in cases {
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

#[test]
fn reads_position() {
    let reading: BTreeSet<&str> = [
        ALERT_KIND,
        GOAL_KIND,
        LATEST_KIND,
        TICKER_KIND,
        CHAT_KIND,
        FRAME_KIND,
    ]
    .into_iter()
    .filter(|kind_id| stylesheet(kind_id).contains("data-position"))
    .collect();

    assert_eq!(reading, BTreeSet::from([CHAT_KIND, FRAME_KIND]));
}
