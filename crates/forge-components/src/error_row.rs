use crate::{ActivePresentation, TINT_FILL_ALPHA};
use gpui::{
    App, ClickEvent, Div, ElementId, IntoElement, ParentElement, Rems, SharedString, Styled,
    Window, div, px,
};

use crate::buttons::ghost_button;
use crate::icons::{Icon, icon};
use crate::palette::{ForgePalette, with_alpha};
use crate::tokens::{
    BORDER_THIN, Density, FONT_SM, FONT_XS, Radius, Spacing, design_rems, radius, spacing,
};
use crate::tr;

const GLYPH: Rems = design_rems(13.0);

fn error_frame(message: SharedString, palette: &ForgePalette, density: Density, cx: &App) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xs, density))
        .px(spacing(Spacing::Sm, density))
        .py(spacing(Spacing::Xs, density))
        .rounded(radius(Radius::Sm))
        .bg(with_alpha(palette.danger, TINT_FILL_ALPHA))
        .border(BORDER_THIN)
        .border_color(palette.danger)
        .child(icon(Icon::AlertTriangle, GLYPH, palette.danger))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(FONT_SM)
                .text_color(palette.danger)
                .child(message),
        )
}

pub fn error_row(
    message: impl Into<SharedString>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    error_frame(message.into(), palette, density, cx)
}

pub(crate) fn compact_error_with_retry(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
    palette: &ForgePalette,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let message: SharedString = message.into();
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_start()
        .gap(spacing(Spacing::Xs, density))
        .px(spacing(Spacing::Xs, density))
        .py(spacing(Spacing::Xs, density))
        .rounded(radius(Radius::Sm))
        .bg(with_alpha(palette.danger, TINT_FILL_ALPHA))
        .border(BORDER_THIN)
        .border_color(palette.danger)
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(spacing(Spacing::Xs, density))
                .child(icon(Icon::AlertTriangle, GLYPH, palette.danger))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .font_family(cx.body_family())
                        .text_size(FONT_XS)
                        .text_color(palette.danger)
                        .child(message),
                ),
        )
        .child(ghost_button(tr!("widget_field_retry"), palette).on_click(id, on_retry))
}

pub fn error_row_with_retry(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
    palette: &ForgePalette,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    error_frame(message.into(), palette, density, cx)
        .child(ghost_button(tr!("widget_field_retry"), palette).on_click(id, on_retry))
}
