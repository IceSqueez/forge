use gpui::{App, IntoElement, ParentElement, SharedString, Styled, div, px};

use crate::ActivePresentation;
use crate::icons::{Icon, icon};
use crate::palette::{ForgePalette, with_alpha};
use crate::tokens::{
    BORDER_THIN, Density, FONT_SM, FONT_XS, Radius, Spacing, TINT_FILL_ALPHA, radius, spacing,
};

pub fn warning_banner(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(spacing(Spacing::Sm, density))
        .py(spacing(Spacing::Sm, density))
        .px(spacing(Spacing::Md, density))
        .rounded(radius(Radius::Md))
        .border(BORDER_THIN)
        .border_color(palette.warning)
        .bg(with_alpha(palette.warning, TINT_FILL_ALPHA))
        .child(icon(Icon::AlertTriangle, FONT_SM, palette.warning))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(spacing(Spacing::Xxs, density))
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(FONT_SM)
                        .text_color(palette.text_primary)
                        .child(title.into()),
                )
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(FONT_XS)
                        .text_color(palette.text_secondary)
                        .child(detail.into()),
                ),
        )
}
