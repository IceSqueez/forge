#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{GOAL_KIND, registry};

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

fn default_preview() -> PreviewComposition {
    let defaults = registry()
        .get(GOAL_KIND)
        .expect("the goal kind ships")
        .default_config();
    preview_of(&defaults)
}

#[test]
fn default_preview_shows_tally_without_label_line() {
    assert_eq!(line_texts(&default_preview()), ["0 / 100"]);
}

#[test]
fn default_preview_shows_empty_bar() {
    assert_eq!(default_preview().fill, Some(0.0));
}
