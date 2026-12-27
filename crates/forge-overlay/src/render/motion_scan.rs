use crate::catalog::descriptor::OverlayKindDescriptor;
use crate::render::page_contract::BIND_ATTRIBUTE;

const ID_ATTRIBUTE_NAME: &str = "id";
const ATTRIBUTE_ASSIGN: char = '=';
const REVEAL_CALL: &str = "forge.show(";
const RETIRED_ANIMATION_ATTRIBUTE: &str = "data-animation";
const ATTRIBUTE_QUOTES: [char; 2] = ['"', '\''];
const VALUE_TERMINATORS: [char; 4] = ['"', '\'', '>', '/'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionIssue {
    RevealTargetMissing,
    TextTargetsMissing,
    RevealCallMissing,
    RetiredAnimationRules,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverriddenSources<'a> {
    pub markup: Option<&'a str>,
    pub style: Option<&'a str>,
    pub behavior: Option<&'a str>,
}

pub fn motion_issues(
    descriptor: &dyn OverlayKindDescriptor,
    sources: OverriddenSources<'_>,
) -> Vec<MotionIssue> {
    let profile = descriptor.motion();
    if !profile.axes.any() {
        return Vec::new();
    }
    let mut issues = Vec::new();
    if let Some(markup) = sources.markup {
        if !declares_id(markup, profile.reveal_target_id) {
            issues.push(MotionIssue::RevealTargetMissing);
        }
        if profile.axes.text_effect && !markup.contains(BIND_ATTRIBUTE) {
            issues.push(MotionIssue::TextTargetsMissing);
        }
    }
    if sources
        .behavior
        .is_some_and(|behavior| !behavior.contains(REVEAL_CALL))
    {
        issues.push(MotionIssue::RevealCallMissing);
    }
    if sources
        .style
        .is_some_and(|style| style.contains(RETIRED_ANIMATION_ATTRIBUTE))
    {
        issues.push(MotionIssue::RetiredAnimationRules);
    }
    issues
}

fn declares_id(markup: &str, id: &str) -> bool {
    let lowered = markup.to_ascii_lowercase();
    lowered.match_indices(ID_ATTRIBUTE_NAME).any(|(at, _)| {
        let stands_alone = markup[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        stands_alone
            && assigned_value(&markup[at + ID_ATTRIBUTE_NAME.len()..])
                .is_some_and(|value| names_id(value, id))
    })
}

fn assigned_value(after_name: &str) -> Option<&str> {
    let value = after_name
        .trim_start()
        .strip_prefix(ATTRIBUTE_ASSIGN)?
        .trim_start();
    Some(value.strip_prefix(ATTRIBUTE_QUOTES).unwrap_or(value))
}

fn names_id(value: &str, id: &str) -> bool {
    value.strip_prefix(id).is_some_and(|rest| {
        rest.is_empty()
            || rest.starts_with(|c: char| c.is_whitespace() || VALUE_TERMINATORS.contains(&c))
    })
}

#[cfg(test)]
mod tests {
    mod declares_id {
        use rstest::rstest;

        use super::super::declares_id;

        #[rstest]
        #[case::double_quoted(r#"<div id="stage">"#)]
        #[case::uppercase_name(r#"<div ID="stage">"#)]
        #[case::mixed_case_single_quoted(r#"<div Id='stage'>"#)]
        #[case::spaced_equals(r#"<div id = "stage">"#)]
        #[case::newlines_around_equals("<div id\n=\n'stage'>")]
        #[case::after_other_attribute(r#"<div class="a" id="stage" >"#)]
        #[case::tab_before_name("<div\n\tid=\"stage\">")]
        #[case::unquoted("<div id=stage>")]
        #[case::self_closing(r#"<div id="stage"/>"#)]
        fn accepts_legal_spelling(#[case] markup: &str) {
            assert!(declares_id(markup, "stage"));
        }

        #[rstest]
        #[case::data_attribute(r#"<div data-id="stage">"#)]
        #[case::suffixed_name(r#"<div sid="stage">"#)]
        #[case::longer_value(r#"<div id="stages">"#)]
        #[case::hyphenated_value(r#"<div id="stage-2">"#)]
        #[case::other_value(r#"<div id="main">"#)]
        #[case::inside_class_value(r#"<div class="id stage">"#)]
        #[case::colon_separator(r#"<div id:"stage">"#)]
        #[case::empty_markup("")]
        fn rejects_lookalike(#[case] markup: &str) {
            assert!(!declares_id(markup, "stage"));
        }

        #[test]
        fn finds_declaration_after_lookalike() {
            assert!(declares_id(
                r#"<i data-id="stage"></i><div id="stage"></div>"#,
                "stage"
            ));
        }
    }
}
