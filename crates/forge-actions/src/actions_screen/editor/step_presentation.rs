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
