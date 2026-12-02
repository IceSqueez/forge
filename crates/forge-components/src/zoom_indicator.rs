use gpui::{
    AbsoluteLength, App, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div,
};

use crate::icons::{Icon, icon};
use crate::palette::ForgePalette;
use crate::presentation::ActivePresentation;
use crate::tokens::{
    BORDER_THIN, Elevation, FONT_SM, Radius, Spacing, elevation_shadow, radius, spacing,
};

#[derive(IntoElement)]
pub struct ZoomIndicator {
    label: SharedString,
    below: AbsoluteLength,
    palette: ForgePalette,
}

pub fn zoom_indicator(
    label: impl Into<SharedString>,
    below: impl Into<AbsoluteLength>,
    palette: &ForgePalette,
) -> ZoomIndicator {
    ZoomIndicator {
        label: label.into(),
        below: below.into(),
        palette: *palette,
    }
}

impl RenderOnce for ZoomIndicator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let density = cx.density();
        let palette = self.palette;
        div()
            .absolute()
            .top(self.below)
            .pt(spacing(Spacing::Sm, density))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xs, density))
                    .px(spacing(Spacing::Md, density))
                    .py(spacing(Spacing::Xs, density))
                    .rounded(radius(Radius::Md))
                    .border(BORDER_THIN)
                    .border_color(palette.border_regular)
                    .bg(palette.elevated)
                    .shadow(elevation_shadow(Elevation::Toast))
                    .child(icon(Icon::Search, FONT_SM, palette.text_muted))
                    .child(
                        div()
                            .font_family(cx.mono_family())
                            .text_size(FONT_SM)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(self.label),
                    ),
            )
    }
}
