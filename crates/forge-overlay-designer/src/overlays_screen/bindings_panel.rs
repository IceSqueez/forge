use forge_components::Density;
use forge_components::FONT_LABEL;
use forge_components::FONT_META;
use forge_components::FONT_MICRO;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use std::ops::Range;

use forge_components::{
    ActivePresentation, BORDER_THIN, FONT_XXS, ForgePalette, scaled, section_label, tr,
};
use forge_overlay::config::{
    AUTHOR, AUTHOR_COLOR, AVATAR, BADGES, BORDER_COLOR, EVENT, FONT, HEADLINE, ICON, LABEL,
    MAIN_TEXT_COLOR, MESSAGE, MESSAGE_ID, PLACEHOLDER, PLATFORM, POSITION, SLOT, SUBLINE, TARGET,
    TEXT_COLOR, TEXT_SIZE, USER_ID, VALUE,
};
use forge_overlay::{
    AVATAR_FUNCTION, CONTENT_FUNCTION, READY_FUNCTION, REMOVE_FUNCTION, SET_FUNCTION,
    SHOW_FUNCTION, SOUND_FUNCTION,
};
use forge_overlay::{LookContract, PAGE_CONTRACT, PageContract, PageFunction};
use gpui::{
    AnyElement, App, Div, HighlightStyle, Hsla, Pixels, Rems, Rgba, StyledText, div, prelude::*, px,
};

use super::base_sections::base_label;

const GROUP_TOP_GAP: Pixels = px(14.0);
const GROUP_HEADING_GAP: Pixels = px(8.0);

const INTRO_FS: Rems = FONT_LABEL;
const INTRO_LINE_H: Rems = design_rems(18.4);
const INTRO_GAP: Pixels = px(14.0);

const CODE_FS: Rems = FONT_META;
const ENTRY_GAP: Pixels = px(8.0);

const CHIP_FS: Rems = FONT_MICRO;
const CHIP_RADIUS: Rems = design_rems(4.0);
const CHIP_PAD_V: Pixels = px(2.0);
const CHIP_GAP: Pixels = px(5.0);

const EXAMPLE_NAME: &str = "name";
const EXAMPLE_TEXT: &str = "text";
const CONFIG_ARGUMENT: &str = "config";

const FORMAT_ISOLATION_MARKS: [char; 2] = ['\u{2068}', '\u{2069}'];

pub(super) fn bindings_reference(
    look: Option<&LookContract>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Vec<AnyElement> {
    let contract = &PAGE_CONTRACT;
    let mut sections = vec![
        div()
            .pb(spacing(Spacing::Sm, density))
            .child(section_label(
                tr!("overlays_bindings_heading").to_uppercase(),
                palette,
                cx,
            ))
            .into_any_element(),
        intro(contract, palette, density, cx),
        group(tr!("overlays_bindings_api_heading"), palette, density, cx)
            .children(
                contract
                    .functions
                    .iter()
                    .map(|function| function_entry(function, palette, density, cx)),
            )
            .into_any_element(),
    ];
    let runtime = group(
        tr!("overlays_bindings_runtime_heading"),
        palette,
        density,
        cx,
    )
    .children(runtime_entries(contract, palette, density, cx))
    .into_any_element();
    match look {
        Some(look) => sections.extend([
            group(
                tr!("overlays_bindings_content_heading"),
                palette,
                density,
                cx,
            )
            .child(content_fields(look, palette, density, cx))
            .into_any_element(),
            runtime,
            group(
                tr!("overlays_bindings_config_heading"),
                palette,
                density,
                cx,
            )
            .child(config_keys(look, palette, density, cx))
            .into_any_element(),
        ]),
        None => sections.extend([
            runtime,
            div()
                .pt(scaled(GROUP_TOP_GAP, density))
                .child(summary(
                    tr!("overlays_bindings_look_unavailable"),
                    palette,
                    cx,
                ))
                .into_any_element(),
        ]),
    }
    sections
}

fn group(heading: String, palette: &ForgePalette, density: Density, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .pt(scaled(GROUP_TOP_GAP, density))
        .child(
            div()
                .pb(scaled(GROUP_HEADING_GAP, density))
                .child(section_label(heading.to_uppercase(), palette, cx)),
        )
}

fn intro(
    contract: &PageContract,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let tokens = intro_tokens(contract);
    let text = strip_isolation(&tr!(
        "overlays_bindings_intro",
        marker = tokens.marker.as_str(),
        call = tokens.call.as_str(),
        writer = tokens.writer.as_str()
    ));
    let ranges = code_ranges(&text, &[&tokens.call, &tokens.marker, &tokens.writer]);
    let highlight = HighlightStyle {
        color: Some(Hsla::from(palette.brand)),
        ..HighlightStyle::default()
    };
    let mono = cx.mono_family();
    let styled = StyledText::new(text)
        .with_highlights(ranges.iter().map(|range| (range.clone(), highlight)))
        .with_font_family_overrides(ranges.into_iter().map(|range| (range, mono.clone())));

    div()
        .pb(scaled(INTRO_GAP, density))
        .font_family(cx.body_family())
        .text_size(INTRO_FS)
        .line_height(INTRO_LINE_H)
        .text_color(palette.text_secondary)
        .child(styled)
        .into_any_element()
}

struct IntroTokens {
    marker: String,
    call: String,
    writer: String,
}

fn intro_tokens(contract: &PageContract) -> IntroTokens {
    let marker = format!("{}=\"{EXAMPLE_NAME}\"", contract.bind.attribute);
    let writer = format!("{}.{}", contract.namespace, contract.bind.writer);
    let call = format!("{writer}({EXAMPLE_NAME}, {EXAMPLE_TEXT})");
    IntroTokens {
        marker,
        call,
        writer,
    }
}

fn function_entry(
    function: &PageFunction,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let callback = function
        .callback
        .map(|shape| code_line(shape, palette.text_muted, cx));
    div()
        .pb(scaled(ENTRY_GAP, density))
        .flex()
        .flex_col()
        .children(
            function
                .calls
                .iter()
                .map(|call| code_line(call, palette.success, cx)),
        )
        .children(callback)
        .children(function_summary(function.name).map(|text| summary(text, palette, cx)))
        .into_any_element()
}

fn runtime_entries(
    contract: &PageContract,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Vec<AnyElement> {
    let attribute = &contract.body_attribute;
    contract
        .custom_properties
        .iter()
        .map(|property| (property.property.to_owned(), property.config_key))
        .chain(std::iter::once((
            format!("{}[{}]", attribute.element, attribute.attribute),
            attribute.config_key,
        )))
        .map(|(code, config_key)| {
            div()
                .pb(scaled(ENTRY_GAP, density))
                .flex()
                .flex_col()
                .child(code_line(&code, palette.info, cx))
                .children(runtime_summary(config_key).map(|text| summary(text, palette, cx)))
                .into_any_element()
        })
        .collect()
}

fn content_fields(
    look: &LookContract,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    if look.content_keys.is_empty() {
        return summary(tr!("overlays_bindings_content_empty"), palette, cx);
    }
    div()
        .flex()
        .flex_col()
        .gap(scaled(CHIP_GAP, density))
        .children(look.content_keys.iter().map(|key| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(scaled(CHIP_GAP, density))
                .child(key_chip(key, palette, density, cx))
                .children(binding_label(key).map(|label| summary(label, palette, cx)))
        }))
        .into_any_element()
}

fn config_keys(
    look: &LookContract,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    if look.config_keys.is_empty() {
        return summary(tr!("overlays_bindings_config_empty"), palette, cx);
    }
    div()
        .flex()
        .flex_col()
        .children(look.config_keys.iter().map(|entry| {
            div()
                .pb(scaled(ENTRY_GAP, density))
                .flex()
                .flex_col()
                .child(code_line(
                    &format!("{CONFIG_ARGUMENT}.{}", entry.key),
                    palette.warning,
                    cx,
                ))
                .children(binding_label(entry.key).map(|label| summary(label, palette, cx)))
        }))
        .into_any_element()
}

fn key_chip(key: &str, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
    div()
        .flex_none()
        .px(spacing(Spacing::Xs, density))
        .py(scaled(CHIP_PAD_V, density))
        .rounded(CHIP_RADIUS)
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .bg(palette.elevated)
        .font_family(cx.mono_family())
        .text_size(CHIP_FS)
        .text_color(palette.warning)
        .child(key.to_owned())
        .into_any_element()
}

fn code_line(code: &str, tone: Rgba, cx: &App) -> AnyElement {
    div()
        .font_family(cx.mono_family())
        .text_size(CODE_FS)
        .text_color(tone)
        .child(code.to_owned())
        .into_any_element()
}

fn summary(text: String, palette: &ForgePalette, cx: &App) -> AnyElement {
    div()
        .font_family(cx.body_family())
        .text_size(FONT_XXS)
        .text_color(palette.text_faint)
        .child(text)
        .into_any_element()
}

fn function_summary(name: &str) -> Option<String> {
    match name {
        READY_FUNCTION => Some(tr!("overlays_bindings_fn_ready")),
        CONTENT_FUNCTION => Some(tr!("overlays_bindings_fn_content")),
        SET_FUNCTION => Some(tr!("overlays_bindings_fn_set")),
        SHOW_FUNCTION => Some(tr!("overlays_bindings_fn_show")),
        SOUND_FUNCTION => Some(tr!("overlays_bindings_fn_sound")),
        REMOVE_FUNCTION => Some(tr!("overlays_bindings_fn_remove")),
        AVATAR_FUNCTION => Some(tr!("overlays_bindings_fn_avatar")),
        _ => None,
    }
}

fn runtime_summary(config_key: &str) -> Option<String> {
    match config_key {
        MAIN_TEXT_COLOR => Some(tr!("overlays_bindings_runtime_main_text_color")),
        TEXT_COLOR => Some(tr!("overlays_bindings_runtime_text_color")),
        BORDER_COLOR => Some(tr!("overlays_bindings_runtime_border_color")),
        FONT => Some(tr!("overlays_bindings_runtime_font")),
        TEXT_SIZE => Some(tr!("overlays_bindings_runtime_text_size")),
        POSITION => Some(tr!("overlays_bindings_runtime_position")),
        _ => base_label(config_key),
    }
}

fn binding_label(key: &str) -> Option<String> {
    match key {
        HEADLINE => Some(tr!("overlays_bindings_field_headline")),
        SUBLINE => Some(tr!("overlays_bindings_field_subline")),
        AUTHOR => Some(tr!("overlays_bindings_field_author")),
        AUTHOR_COLOR => Some(tr!("overlays_bindings_field_author_color")),
        BADGES => Some(tr!("overlays_bindings_field_badges")),
        MESSAGE => Some(tr!("overlays_bindings_field_message")),
        LABEL => Some(tr!("overlays_bindings_field_label")),
        VALUE => Some(tr!("overlays_bindings_field_value")),
        TARGET => Some(tr!("overlays_bindings_field_target")),
        PLACEHOLDER => Some(tr!("overlays_bindings_field_placeholder")),
        ICON => Some(tr!("overlays_bindings_field_icon")),
        SLOT => Some(tr!("overlays_bindings_field_slot")),
        PLATFORM => Some(tr!("overlays_bindings_field_platform")),
        MESSAGE_ID => Some(tr!("overlays_bindings_field_message_id")),
        USER_ID => Some(tr!("overlays_bindings_field_user_id")),
        EVENT => Some(tr!("overlays_bindings_field_event")),
        AVATAR => Some(tr!("overlays_bindings_field_avatar")),
        _ => base_label(key),
    }
}

fn strip_isolation(text: &str) -> String {
    text.replace(FORMAT_ISOLATION_MARKS, "")
}

fn code_ranges(text: &str, tokens: &[&str]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for token in tokens.iter().filter(|token| !token.is_empty()) {
        for (start, matched) in text.match_indices(token) {
            let range = start..start + matched.len();
            let overlaps = ranges
                .iter()
                .any(|taken| taken.start < range.end && range.start < taken.end);
            if !overlaps {
                ranges.push(range);
            }
        }
    }
    ranges.sort_by_key(|range| range.start);
    ranges
}
