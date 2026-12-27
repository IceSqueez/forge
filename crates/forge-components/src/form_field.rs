use crate::FONT_LABEL;
use crate::FONT_META;
use crate::cards::field_label;
use crate::icons::{Icon, icon};
use crate::key_activation::KeyActivated;
use crate::palette::ForgePalette;
use crate::toggle::toggle;
use crate::tokens::Density;
use crate::tokens::Spacing;
use crate::tokens::spacing;
use crate::tokens::{BORDER_THIN, FONT_SM, FONT_XS, FONT_XXS, Radius, radius, scaled};
use crate::tr;
use crate::{ActivePresentation, FONT_FIELD};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Pixels, Rems, SharedString, Window, div, prelude::*, px,
};

pub const NAME_FIELD_LIMIT: usize = 64;
const ROW_PAD_X: Pixels = px(12.0);
const ROW_PAD_Y: Pixels = px(8.0);
const HINT_FONT: Rems = FONT_META;
const NOTE_FONT: Rems = FONT_LABEL;
const RETRY_GAP: Pixels = px(5.0);
const CHOICE_GAP: Pixels = px(8.0);
const COMPACT_FIELD_PAD_V: Pixels = px(7.0);

pub fn field_column(
    palette: &ForgePalette,
    label: &str,
    hint: Option<&str>,
    error: Option<&str>,
    control: AnyElement,
    density: Density,
    cx: &App,
) -> AnyElement {
    let mut column = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(spacing(Spacing::Xxs, density))
        .child(field_label(palette, label.to_uppercase(), control));
    if let Some(error) = error {
        column = column.child(failure_note(error, palette, density, cx));
    } else if let Some(hint) = hint {
        column = column.child(
            div()
                .font_family(cx.body_family())
                .text_size(HINT_FONT)
                .text_color(palette.text_faint)
                .child(hint.to_owned()),
        );
    }
    column.into_any_element()
}

pub fn toggle_row(
    id: impl Into<ElementId>,
    value: bool,
    palette: &ForgePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    density: Density,
    cx: &App,
) -> AnyElement {
    let (state_label, state_color) = if value {
        (tr!("widget_toggle_on"), palette.success)
    } else {
        (tr!("widget_toggle_off"), palette.danger)
    };
    field_frame(palette, density)
        .justify_between()
        .child(
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_FIELD)
                .text_color(state_color)
                .child(state_label),
        )
        .child(
            toggle(value, palette)
                .on_color(palette.success)
                .on_click(id, on_click),
        )
        .into_any_element()
}

pub fn choice_trigger(
    id: impl Into<ElementId>,
    selected: SharedString,
    has_selection: bool,
    palette: &ForgePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    density: Density,
    cx: &App,
) -> AnyElement {
    let text_color = if has_selection {
        palette.text_primary
    } else {
        palette.text_muted
    };
    let border_active = palette.border_active;
    field_frame(palette, density)
        .id(id)
        .justify_between()
        .gap(scaled(CHOICE_GAP, density))
        .cursor_pointer()
        .hover(move |s| s.border_color(border_active))
        .key_activated(palette.text_primary)
        .on_click(on_click)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(FONT_FIELD)
                .text_color(text_color)
                .child(selected),
        )
        .child(icon(Icon::ChevronDown, FONT_FIELD, palette.text_faint))
        .into_any_element()
}

pub fn failure_note(
    reason: &str,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xs, density))
        .child(icon(Icon::AlertCircle, FONT_XS, palette.danger))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(NOTE_FONT)
                .text_color(palette.danger)
                .child(reason.to_owned()),
        )
        .into_any_element()
}

pub fn failure_with_retry(
    id: impl Into<ElementId>,
    reason: &str,
    palette: &ForgePalette,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    density: Density,
    cx: &App,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(spacing(Spacing::Xs, density))
        .child(failure_note(reason, palette, density, cx))
        .child(
            div()
                .id(id)
                .key_activated(palette.info)
                .flex()
                .items_center()
                .gap(scaled(RETRY_GAP, density))
                .cursor_pointer()
                .on_click(on_retry)
                .child(icon(Icon::Refresh, FONT_XXS, palette.info))
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(NOTE_FONT)
                        .text_color(palette.info)
                        .child(tr!("widget_field_retry")),
                ),
        )
        .into_any_element()
}

pub fn field_frame(palette: &ForgePalette, density: Density) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .px(scaled(ROW_PAD_X, density))
        .py(scaled(ROW_PAD_Y, density))
        .rounded(radius(Radius::Sm))
        .border(BORDER_THIN)
        .border_color(palette.border_input)
        .bg(palette.shell)
}

pub fn parse_int_in_range(raw: &str, min: i64, max: i64) -> Option<i64> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|value| (min..=max).contains(value))
}

pub fn int_entry_invalid(raw: &str, min: i64, max: i64, required: bool) -> bool {
    if raw.trim().is_empty() {
        required
    } else {
        parse_int_in_range(raw, min, max).is_none()
    }
}

pub fn int_range_hint(min: i64, max: i64) -> String {
    if max == i64::MAX {
        tr!("widget_field_range_open", min = min.to_string())
    } else {
        tr!(
            "widget_field_range",
            min = min.to_string(),
            max = max.to_string()
        )
    }
}

pub fn setting_choice_trigger(
    id: impl Into<ElementId>,
    selected: impl Into<SharedString>,
    palette: &ForgePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    density: Density,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .px(spacing(Spacing::Sm, density))
        .py(scaled(COMPACT_FIELD_PAD_V, density))
        .rounded(radius(Radius::Sm))
        .bg(palette.base)
        .border(BORDER_THIN)
        .border_color(palette.border_input)
        .cursor_pointer()
        .key_activated(palette.text_primary)
        .on_click(on_click)
        .gap(spacing(Spacing::Xs, density))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(cx.body_family())
                .text_size(FONT_SM)
                .text_color(palette.text_primary)
                .child(selected.into()),
        )
        .child(
            div()
                .flex_none()
                .child(icon(Icon::ChevronDown, FONT_XS, palette.text_faint)),
        )
}

pub fn readonly_mono_field(
    content: impl Into<SharedString>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(spacing(Spacing::Xs, density))
        .py(scaled(COMPACT_FIELD_PAD_V, density))
        .px(spacing(Spacing::Sm, density))
        .rounded(radius(Radius::Md))
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .bg(palette.shell)
        .child(
            div()
                .min_w(px(0.0))
                .overflow_hidden()
                .text_ellipsis()
                .font_family(cx.mono_family())
                .text_size(FONT_XS)
                .text_color(palette.text_primary)
                .child(content.into()),
        )
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod parse_int_in_range {
        use super::*;

        #[rstest]
        #[case::inside(1, 10, "5", 5)]
        #[case::at_min(1, 10, "1", 1)]
        #[case::at_max(1, 10, "10", 10)]
        #[case::padded(1, 10, "  7  ", 7)]
        #[case::plus_sign(1, 10, "+3", 3)]
        #[case::negative_min(-10, -1, "-10", -10)]
        #[case::negative_max(-10, -1, "-1", -1)]
        #[case::zero_inside(-5, 5, "0", 0)]
        #[case::single_value_range(0, 0, "0", 0)]
        fn accepts_whole_numbers_within_bounds(
            #[case] min: i64,
            #[case] max: i64,
            #[case] raw: &str,
            #[case] expected: i64,
        ) {
            assert_eq!(parse_int_in_range(raw, min, max), Some(expected));
        }

        #[rstest]
        #[case::below_min(1, 10, "0")]
        #[case::above_max(1, 10, "11")]
        #[case::below_negative_min(-10, -1, "-11")]
        #[case::above_negative_max(-10, -1, "0")]
        #[case::empty(1, 10, "")]
        #[case::blank(1, 10, "   ")]
        #[case::letters(1, 10, "abc")]
        #[case::decimal(1, 5000, "5.5")]
        #[case::exponent(1, 5000, "1e3")]
        #[case::inner_space(1, 5000, "5 5")]
        #[case::overflow(1, i64::MAX, "9223372036854775808")]
        fn rejects_out_of_range_or_non_integer(
            #[case] min: i64,
            #[case] max: i64,
            #[case] raw: &str,
        ) {
            assert_eq!(parse_int_in_range(raw, min, max), None);
        }
    }

    mod int_entry_invalid {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::tab_newline("\t\n")]
        fn flags_blank_when_required(#[case] raw: &str) {
            assert!(int_entry_invalid(raw, 1, 10, true));
        }

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::tab_newline("\t\n")]
        fn accepts_blank_when_optional(#[case] raw: &str) {
            assert!(!int_entry_invalid(raw, 1, 10, false));
        }

        #[rstest]
        #[case::letters("abc", true)]
        #[case::above_max("11", true)]
        #[case::below_min("0", true)]
        #[case::in_range("5", false)]
        fn judges_non_blank_entry_regardless_of_required(
            #[case] raw: &str,
            #[case] invalid: bool,
            #[values(true, false)] required: bool,
        ) {
            assert_eq!(int_entry_invalid(raw, 1, 10, required), invalid);
        }
    }
}
