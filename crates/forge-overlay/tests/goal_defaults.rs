#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
mod common;
use common::{GOAL_KIND, registry, text};

use forge_overlay::config::{LABEL, TARGET, VALUE};
use forge_overlay::{OverlayConfig, PreviewComposition};
use forge_types::NamesLanguage;

fn preview_of(config: &OverlayConfig) -> PreviewComposition {
    registry()
        .get(GOAL_KIND)
        .expect("the goal kind ships")
        .preview(config, NamesLanguage::default())
}

fn line_texts(composition: &PreviewComposition) -> Vec<&str> {
    composition
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect()
}

#[test]
fn a_new_goal_starts_with_no_label_a_zero_value_and_a_hundred_target() {
    let defaults = registry()
        .get(GOAL_KIND)
        .expect("the goal kind ships")
        .default_config();

    assert_eq!(
        [LABEL, VALUE, TARGET].map(|key| defaults.get(key)),
        [Some(&text("")), Some(&text("0")), Some(&text("100"))]
    );
}

#[test]
fn a_new_goal_previews_an_empty_bar_with_no_label_line() {
    let defaults = registry()
        .get(GOAL_KIND)
        .expect("the goal kind ships")
        .default_config();

    let composition = preview_of(&defaults);

    assert_eq!(line_texts(&composition), ["0 / 100"]);
    assert_eq!(composition.fill, Some(0.0));
}

#[test]
fn a_goal_saved_with_its_own_label_and_numbers_previews_those_not_the_defaults() {
    let stored = OverlayConfig::from([
        (LABEL.to_owned(), text("Bits goal")),
        (VALUE.to_owned(), text("7")),
        (TARGET.to_owned(), text("50")),
    ]);

    let composition = preview_of(&stored);

    assert_eq!(line_texts(&composition), ["Bits goal", "7 / 50"]);
    assert_eq!(composition.fill, Some(0.14));
}
