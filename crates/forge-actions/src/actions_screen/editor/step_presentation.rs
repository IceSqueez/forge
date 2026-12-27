use super::step_settings_detail::declared_settings_detail;
use super::*;
use forge_components::{ActivePresentation, FONT_XS, ForgePalette, tr};
use forge_form_kit::ChoiceOption;
use forge_form_kit::variant_kind_color;
use forge_registry::{StepCardDetail, SubActionRunner};
use forge_types::{SubActionStep, VariantKind};
use forge_ui_base::resolve_message;
use gpui::{AnyElement, App, HighlightStyle, Hsla, Rgba, SharedString, StyledText, div};
use std::collections::HashMap;
use std::ops::Range;

pub(super) fn option_label_detail(
    options_key: &str,
    value: &str,
    select_options: &HashMap<String, Vec<ChoiceOption>>,
) -> String {
    let is_templated = forge_types::variable_references(value).next().is_some();
    if value.is_empty() || is_templated {
        return value.to_owned();
    }
    let Some(options) = select_options.get(options_key) else {
        return String::new();
    };
    options
        .iter()
        .find(|option| option.value == value)
        .map(|option| option.label.clone())
        .unwrap_or_else(|| tr!("action_editor_option_missing"))
}

pub(super) fn shown_card_detail(
    detail: StepCardDetail,
    select_options: &HashMap<String, Vec<ChoiceOption>>,
) -> String {
    match detail {
        StepCardDetail::Text(text) => text,
        StepCardDetail::Message(message) => resolve_message(&message).inline(),
        StepCardDetail::OptionLabel { options_key, value } => {
            option_label_detail(options_key, &value, select_options)
        }
    }
}

pub(in crate::actions_screen) fn step_card_detail(
    runner: Option<&dyn SubActionRunner>,
    step: &SubActionStep,
    select_options: &HashMap<String, Vec<ChoiceOption>>,
) -> Option<String> {
    let runner = runner?;
    match runner.card_detail(&step.config) {
        Some(detail) => Some(shown_card_detail(detail, select_options)),
        None => declared_settings_detail(runner, &step.config, select_options),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VariableSegment<'a> {
    Text(&'a str),
    Variable(&'a str),
    FormattedVariable { name: &'a str, pattern: &'a str },
}

fn variable_segments(s: &str) -> Vec<VariableSegment<'_>> {
    forge_types::TemplatePieces::new(s)
        .map(|piece| match piece {
            forge_types::TemplatePiece::Literal(text) => VariableSegment::Text(text),
            forge_types::TemplatePiece::Reference {
                name,
                format: Some(pattern),
                ..
            } => VariableSegment::FormattedVariable { name, pattern },
            forge_types::TemplatePiece::Reference { raw, .. } => VariableSegment::Variable(raw),
        })
        .collect()
}

fn push_highlighted(
    text: &mut String,
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
    part: &str,
    color: Rgba,
) {
    let start = text.len();
    text.push_str(part);
    highlights.push((
        start..text.len(),
        HighlightStyle {
            color: Some(Hsla::from(color)),
            ..HighlightStyle::default()
        },
    ));
}

pub(super) fn variable_text(s: &str, palette: &ForgePalette, cx: &App) -> AnyElement {
    let mut text = String::with_capacity(s.len());
    let mut highlights = Vec::new();
    for segment in variable_segments(s) {
        match segment {
            VariableSegment::Text(part) => text.push_str(part),
            VariableSegment::Variable(raw) => {
                push_highlighted(&mut text, &mut highlights, raw, palette.warning)
            }
            VariableSegment::FormattedVariable { name, pattern } => {
                push_highlighted(
                    &mut text,
                    &mut highlights,
                    &format!("%{name}"),
                    palette.warning,
                );
                push_highlighted(
                    &mut text,
                    &mut highlights,
                    &format!(":{pattern}"),
                    variant_kind_color(VariantKind::Datetime, palette),
                );
                push_highlighted(&mut text, &mut highlights, "%", palette.warning);
            }
        }
    }
    div()
        .w_full()
        .min_w_0()
        .truncate()
        .font_family(cx.mono_family())
        .text_size(FONT_XS)
        .text_color(palette.text_muted)
        .child(StyledText::new(SharedString::from(text)).with_highlights(highlights))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use forge_storage::Language;

    use super::*;

    const CLIP_OPTIONS: &str = "clips";
    const AIRHORN_ID: &str = "01JAAAAAAAAAAAAAAAAAAAAAAA";
    const BELL_ID: &str = "01JBBBBBBBBBBBBBBBBBBBBBBB";
    const DANGLING_ID: &str = "01JZZZZZZZZZZZZZZZZZZZZZZZ";
    const MISSING_LABEL: &str = "Not found";

    fn clip_options(clips: &[(&str, &str)]) -> HashMap<String, Vec<ChoiceOption>> {
        HashMap::from([(
            CLIP_OPTIONS.to_owned(),
            clips
                .iter()
                .map(|(id, name)| ChoiceOption::new(*id, *name))
                .collect(),
        )])
    }

    fn card_detail(clip_id: &str, options: &HashMap<String, Vec<ChoiceOption>>) -> String {
        shown_card_detail(
            StepCardDetail::OptionLabel {
                options_key: CLIP_OPTIONS,
                value: clip_id.to_owned(),
            },
            options,
        )
    }

    mod option_label_detail {
        use rstest::rstest;

        use super::*;

        fn loaded() -> HashMap<String, Vec<ChoiceOption>> {
            clip_options(&[(AIRHORN_ID, "Airhorn"), (BELL_ID, "Bell - file missing")])
        }

        #[rstest]
        #[case::plain_label(AIRHORN_ID, "Airhorn")]
        #[case::suffixed_label(BELL_ID, "Bell - file missing")]
        fn resolves_known_value_to_label(#[case] clip_id: &str, #[case] expected: &str) {
            crate::test_support::install_language(Language::En);

            assert_eq!(card_detail(clip_id, &loaded()), expected);
        }

        #[rstest]
        #[case::dangling_value(DANGLING_ID, loaded())]
        #[case::empty_list(AIRHORN_ID, clip_options(&[]))]
        fn flags_value_missing_from_list(
            #[case] clip_id: &str,
            #[case] options: HashMap<String, Vec<ChoiceOption>>,
        ) {
            crate::test_support::install_language(Language::En);

            assert_eq!(card_detail(clip_id, &options), MISSING_LABEL);
        }

        #[rstest]
        #[case::whole_variable("%clip%")]
        #[case::embedded_variable("prefix %x%")]
        fn shows_variable_verbatim(#[case] clip_id: &str) {
            crate::test_support::install_language(Language::En);

            assert_eq!(card_detail(clip_id, &loaded()), clip_id);
        }

        #[test]
        fn stays_blank_for_blank_value() {
            crate::test_support::install_language(Language::En);

            assert_eq!(card_detail("", &loaded()), "");
        }

        #[test]
        fn stays_blank_until_options_load() {
            crate::test_support::install_language(Language::En);

            assert_eq!(card_detail(AIRHORN_ID, &HashMap::new()), "");
        }
    }

    #[rstest::rstest]
    #[case::empty("", vec![])]
    #[case::plain_reference(
        "a %x% b",
        vec![VariableSegment::Text("a "), VariableSegment::Variable("%x%"), VariableSegment::Text(" b")]
    )]
    #[case::formatted_reference(
        "%at:HH:mm%",
        vec![VariableSegment::FormattedVariable { name: "at", pattern: "HH:mm" }]
    )]
    #[case::empty_pattern(
        "%at:%",
        vec![VariableSegment::FormattedVariable { name: "at", pattern: "" }]
    )]
    #[case::invalid_name(
        "%bad name:HH%",
        vec![
            VariableSegment::Text("%"),
            VariableSegment::Text("bad name:HH"),
            VariableSegment::Text("%"),
        ]
    )]
    #[case::trailing_percent("100%", vec![VariableSegment::Text("100"), VariableSegment::Text("%")])]
    #[case::percent_before_word(
        "50% off",
        vec![VariableSegment::Text("50"), VariableSegment::Text("% off")]
    )]
    #[case::adjacent_references(
        "%a%%b%",
        vec![VariableSegment::Variable("%a%"), VariableSegment::Variable("%b%")]
    )]
    #[case::mixed(
        "%user% at %at:d MMMM%!",
        vec![
            VariableSegment::Variable("%user%"),
            VariableSegment::Text(" at "),
            VariableSegment::FormattedVariable { name: "at", pattern: "d MMMM" },
            VariableSegment::Text("!"),
        ]
    )]
    fn variable_segments_split_template(
        #[case] template: &str,
        #[case] expected: Vec<VariableSegment<'static>>,
    ) {
        assert_eq!(variable_segments(template), expected);
    }

    mod push_highlighted {
        use super::*;

        const WARNING: u32 = 0x00ff_aa00;
        const DATETIME: u32 = 0x0000_aaff;

        fn highlighted() -> (String, Vec<(Range<usize>, HighlightStyle)>) {
            let mut text = "Привіт 👋 ".to_owned();
            let mut highlights = Vec::new();
            push_highlighted(&mut text, &mut highlights, "%час", gpui::rgb(WARNING));
            push_highlighted(&mut text, &mut highlights, ":HH:mm", gpui::rgb(DATETIME));
            push_highlighted(&mut text, &mut highlights, "%", gpui::rgb(WARNING));
            (text, highlights)
        }

        #[test]
        fn appends_each_piece_to_text() {
            assert_eq!(highlighted().0, "Привіт 👋 %час:HH:mm%");
        }

        #[test]
        fn records_byte_ranges_on_char_boundaries() {
            let (text, highlights) = highlighted();

            let ranges: Vec<Range<usize>> =
                highlights.iter().map(|(range, _)| range.clone()).collect();

            assert_eq!(ranges, vec![18..25, 25..31, 31..32]);
            assert!(ranges.iter().all(
                |range| text.is_char_boundary(range.start) && text.is_char_boundary(range.end)
            ));
        }

        #[test]
        fn keeps_colour_per_range() {
            let colors: Vec<Option<Hsla>> = highlighted()
                .1
                .iter()
                .map(|(_, style)| style.color)
                .collect();

            assert_eq!(
                colors,
                vec![
                    Some(Hsla::from(gpui::rgb(WARNING))),
                    Some(Hsla::from(gpui::rgb(DATETIME))),
                    Some(Hsla::from(gpui::rgb(WARNING))),
                ]
            );
        }
    }
}
