use forge_components::{ActivePresentation, ForgePalette};
use gpui::{AbsoluteLength, App, FontWeight, IntoElement, ParentElement, Styled, div};

const BRAND_INITIAL: &str = "F";

pub(crate) fn brand_mark(
    size: impl Into<AbsoluteLength>,
    corner: impl Into<AbsoluteLength>,
    glyph: impl Into<AbsoluteLength>,
    palette: &ForgePalette,
    cx: &App,
) -> impl IntoElement {
    let corner: AbsoluteLength = corner.into();
    let size: AbsoluteLength = size.into();
    div()
        .flex_none()
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .rounded(corner)
        .bg(palette.brand)
        .child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::BOLD)
                .text_size(glyph)
                .text_color(palette.shell)
                .child(BRAND_INITIAL),
        )
}
