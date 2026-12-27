#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{LATEST_KIND, registry};

use forge_overlay::config::{HEADLINE, SLOT};
use forge_overlay::{OverlayConfig, PreviewLineRole, PreviewMark, PreviewShape};
use forge_types::{LATEST_DONATION_SLOT, NOW_PLAYING_SLOT, Variant};
use rstest::rstest;

fn latest_config(overrides: &[(&str, &str)]) -> OverlayConfig {
    let reg = registry();
    let look = reg.get(LATEST_KIND).expect("the latest look");
    let mut config = look.default_config();
    for (key, value) in overrides {
        config.insert((*key).to_owned(), Variant::String((*value).to_owned()));
    }
    config
}

fn preview(overrides: &[(&str, &str)]) -> forge_overlay::PreviewComposition {
    let reg = registry();
    let look = reg.get(LATEST_KIND).expect("the latest look");
    look.preview(&latest_config(overrides), forge_types::NamesLanguage::En)
}

#[test]
fn draws_latest_card_shape() {
    assert_eq!(preview(&[]).shape, PreviewShape::LatestCard);
}

#[test]
fn expands_lines_from_sample() {
    let composition = preview(&[]);
    let lines: Vec<(PreviewLineRole, &str)> = composition
        .lines
        .iter()
        .map(|line| (line.role, line.text.as_str()))
        .collect();

    assert_eq!(
        lines,
        vec![
            (PreviewLineRole::Label, "Last donation"),
            (PreviewLineRole::Headline, "PixelPal"),
            (PreviewLineRole::Subline, "\u{20b4}100"),
        ]
    );
}

#[test]
fn headline_follows_template() {
    let composition = preview(&[(HEADLINE, "%user_name% donated")]);

    let headline = composition
        .lines
        .iter()
        .find(|line| line.role == PreviewLineRole::Headline)
        .map(|line| line.text.as_str());

    assert_eq!(headline, Some("PixelPal donated"));
}

#[rstest]
#[case::donation(LATEST_DONATION_SLOT, Some(PreviewMark::Donation))]
#[case::now_playing(NOW_PLAYING_SLOT, Some(PreviewMark::NowPlaying))]
#[case::unknown("unknown_slot", None)]
fn mark_for_slot(#[case] slot: &str, #[case] expected: Option<PreviewMark>) {
    assert_eq!(preview(&[(SLOT, slot)]).mark, expected);
}
