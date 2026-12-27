#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{
    ALERT_KIND, BLANK_KIND, CHAT_KIND, FRAME_KIND, GOAL_KIND, TICKER_KIND, registry,
};

use rstest::rstest;

use forge_overlay::{MotionIssue, OverlayKindDescriptor, OverriddenSources, motion_issues};

const BOUND_TEXT: &str = r#"<span data-bind="headline"></span>"#;

fn issues_of(kind_id: &str, sources: OverriddenSources<'_>) -> Vec<MotionIssue> {
    let reg = registry();
    let descriptor: &dyn OverlayKindDescriptor =
        reg.get(kind_id).expect("a registered builtin kind");
    motion_issues(descriptor, sources)
}

fn markup(markup: &str) -> OverriddenSources<'_> {
    OverriddenSources {
        markup: Some(markup),
        ..OverriddenSources::default()
    }
}

#[test]
fn stock_sources_scan_clean() {
    let reg = registry();
    for descriptor in reg.all() {
        let assets = descriptor.page_assets();
        let sources = OverriddenSources {
            markup: Some(assets.markup),
            style: Some(assets.style),
            behavior: Some(assets.behavior),
        };

        assert_eq!(
            motion_issues(descriptor, sources),
            Vec::new(),
            "{}",
            descriptor.id()
        );
    }
}

#[rstest]
fn no_overrides_report_nothing(
    #[values(ALERT_KIND, CHAT_KIND, FRAME_KIND, GOAL_KIND, TICKER_KIND)] kind_id: &str,
) {
    assert_eq!(issues_of(kind_id, OverriddenSources::default()), Vec::new());
}

#[test]
fn accepts_markup_declaring_reveal_target() {
    let page = format!(r#"<div class="card" id="stage" hidden>{BOUND_TEXT}</div>"#);

    assert_eq!(issues_of(ALERT_KIND, markup(&page)), Vec::new());
}

#[rstest]
#[case::class_attribute(r#"<div class="stage">"#)]
#[case::suffixed_id(r#"<div id="stage-old">"#)]
#[case::empty_id(r#"<div id="">"#)]
#[case::text_content("<div>stage</div><div>")]
fn reports_missing_reveal_target(#[case] opening: &str) {
    let page = format!("{opening}{BOUND_TEXT}</div>");

    assert_eq!(
        issues_of(ALERT_KIND, markup(&page)),
        vec![MotionIssue::RevealTargetMissing]
    );
}

#[rstest]
#[case::row_template(
    r#"<div id="stage"><template id="row-template"></template></div>"#,
    Vec::new()
)]
#[case::wrong_template(
    r#"<div id="stage"><template id="row"></template></div>"#,
    vec![MotionIssue::RevealTargetMissing]
)]
fn chat_reveal_target_is_row_template(#[case] page: &str, #[case] expected: Vec<MotionIssue>) {
    assert_eq!(issues_of(CHAT_KIND, markup(page)), expected);
}

#[rstest]
#[case::alert(ALERT_KIND, vec![MotionIssue::TextTargetsMissing])]
#[case::ticker(TICKER_KIND, vec![MotionIssue::TextTargetsMissing])]
#[case::goal(GOAL_KIND, vec![MotionIssue::TextTargetsMissing])]
#[case::frame_exempt(FRAME_KIND, Vec::new())]
fn reports_missing_text_targets(#[case] kind_id: &str, #[case] expected: Vec<MotionIssue>) {
    let unbound = r#"<div id="stage"><span class="headline"></span></div>"#;

    assert_eq!(issues_of(kind_id, markup(unbound)), expected);
}

#[rstest]
#[case::missing_reported(
    "document.querySelector('#stage').classList.remove('hidden');",
    vec![MotionIssue::RevealCallMissing]
)]
#[case::forge_show_ok(
    "forge.content(function () { forge.show(\"#stage\", 5000); });",
    Vec::new()
)]
fn reveal_call(#[case] behavior: &str, #[case] expected: Vec<MotionIssue>) {
    let sources = OverriddenSources {
        behavior: Some(behavior),
        ..OverriddenSources::default()
    };

    assert_eq!(issues_of(ALERT_KIND, sources), expected);
}

#[rstest]
#[case::keyed_reported(
    r#"body[data-animation="pop"] #stage.hidden { transform: scale(0.9); }"#,
    vec![MotionIssue::RetiredAnimationRules]
)]
#[case::plain_ok("#stage.hidden { opacity: 0; }", Vec::new())]
fn retired_animation_rules(#[case] style: &str, #[case] expected: Vec<MotionIssue>) {
    let sources = OverriddenSources {
        style: Some(style),
        ..OverriddenSources::default()
    };

    assert_eq!(issues_of(TICKER_KIND, sources), expected);
}

#[test]
fn reports_all_issues_together() {
    let sources = OverriddenSources {
        markup: Some("<div><p>static</p></div>"),
        style: Some("body[data-animation] {}"),
        behavior: Some("show();"),
    };

    assert_eq!(
        issues_of(ALERT_KIND, sources),
        vec![
            MotionIssue::RevealTargetMissing,
            MotionIssue::TextTargetsMissing,
            MotionIssue::RevealCallMissing,
            MotionIssue::RetiredAnimationRules,
        ],
    );
}

#[test]
fn kind_without_motion_reports_nothing() {
    let sources = OverriddenSources {
        markup: Some("<p>no targets</p>"),
        style: Some("body[data-animation] {}"),
        behavior: Some("noop();"),
    };

    assert_eq!(issues_of(BLANK_KIND, sources), Vec::new());
}
