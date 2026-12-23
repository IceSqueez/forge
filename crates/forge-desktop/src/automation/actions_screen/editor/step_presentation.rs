use super::step_settings_detail::declared_settings_detail;
use super::*;
use crate::form_kit::option_choices::ChoiceOption;
use crate::form_kit::variant_kind_color::variant_kind_color;
use crate::shared::user_text::resolve_message;
use forge_components::{ActivePresentation, FONT_XS, ForgePalette, tr};
use forge_registry::{StepCardDetail, SubActionRunner};
use forge_types::{SubActionStep, VariantKind};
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

pub(in crate::automation::actions_screen) fn step_card_detail(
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

    #[test]
    fn an_option_label_detail_resolves_the_value_against_the_loaded_options() {
        crate::app::i18n::install_language(Language::En);
        let options = clip_options(&[(AIRHORN_ID, "Airhorn"), (BELL_ID, "Bell - file missing")]);

        for (clip_id, expected) in [
            (AIRHORN_ID, "Airhorn"),
            (BELL_ID, "Bell - file missing"),
            (DANGLING_ID, MISSING_LABEL),
            ("", ""),
            ("%clip%", "%clip%"),
            ("prefix %x%", "prefix %x%"),
        ] {
            assert_eq!(card_detail(clip_id, &options), expected, "{clip_id:?}");
        }
    }

    #[test]
    fn an_option_label_detail_stays_blank_until_the_options_load() {
        crate::app::i18n::install_language(Language::En);

        assert_eq!(card_detail(AIRHORN_ID, &HashMap::new()), "");
    }

    #[test]
    fn an_option_label_detail_flags_a_value_when_the_list_is_empty() {
        crate::app::i18n::install_language(Language::En);

        assert_eq!(card_detail(AIRHORN_ID, &clip_options(&[])), MISSING_LABEL);
    }

    #[test]
    fn variable_segments_split_text_plain_references_and_formatted_references() {
        use VariableSegment::{FormattedVariable, Text, Variable};

        for (template, expected) in [
            ("", vec![]),
            ("a %x% b", vec![Text("a "), Variable("%x%"), Text(" b")]),
            (
                "%at:HH:mm%",
                vec![FormattedVariable {
                    name: "at",
                    pattern: "HH:mm",
                }],
            ),
            (
                "%at:%",
                vec![FormattedVariable {
                    name: "at",
                    pattern: "",
                }],
            ),
            (
                "%bad name:HH%",
                vec![Text("%"), Text("bad name:HH"), Text("%")],
            ),
            ("100%", vec![Text("100"), Text("%")]),
            ("50% off", vec![Text("50"), Text("% off")]),
            ("%a%%b%", vec![Variable("%a%"), Variable("%b%")]),
            (
                "%user% at %at:d MMMM%!",
                vec![
                    Variable("%user%"),
                    Text(" at "),
                    FormattedVariable {
                        name: "at",
                        pattern: "d MMMM",
                    },
                    Text("!"),
                ],
            ),
        ] {
            assert_eq!(variable_segments(template), expected, "{template:?}");
        }
    }

    #[test]
    fn push_highlighted_ranges_are_byte_offsets_that_land_on_char_boundaries() {
        let warning = gpui::rgb(0x00ff_aa00);
        let datetime = gpui::rgb(0x0000_aaff);
        let mut text = "Привіт 👋 ".to_owned();
        let mut highlights = Vec::new();

        push_highlighted(&mut text, &mut highlights, "%час", warning);
        push_highlighted(&mut text, &mut highlights, ":HH:mm", datetime);
        push_highlighted(&mut text, &mut highlights, "%", warning);

        assert_eq!(text, "Привіт 👋 %час:HH:mm%");
        let ranges: Vec<Range<usize>> = highlights.iter().map(|(range, _)| range.clone()).collect();
        assert_eq!(ranges, vec![18..25, 25..31, 31..32]);
        for range in &ranges {
            assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
        }
        assert_eq!(&text[ranges[0].clone()], "%час");
        let colors: Vec<Option<Hsla>> = highlights.iter().map(|(_, style)| style.color).collect();
        assert_eq!(
            colors,
            vec![
                Some(Hsla::from(warning)),
                Some(Hsla::from(datetime)),
                Some(Hsla::from(warning)),
            ]
        );
    }
}
