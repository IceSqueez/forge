use gpui::{
    AbsoluteLength, AnyElement, App, IntoElement, ParentElement, Rems, RenderOnce, Rgba, Styled,
    Window, div,
};

use crate::palette::ForgePalette;
use crate::presentation::ActivePresentation;
use crate::tokens::{BORDER_THIN, Density, Spacing, design_rems, spacing};

const LEFT_SLOT_MIN_W: Rems = design_rems(280.0);

#[derive(IntoElement)]
pub struct ToolbarRow {
    left: AnyElement,
    right: AnyElement,
    attached: Option<(Rgba, Rgba)>,
    density: Option<Density>,
    pad_top: Option<AbsoluteLength>,
    pad_bottom: Option<AbsoluteLength>,
    pad_x: Option<AbsoluteLength>,
    gap: Option<AbsoluteLength>,
    flex_none: bool,
}

pub fn toolbar_row(left: impl IntoElement, right: impl IntoElement) -> ToolbarRow {
    ToolbarRow {
        left: left.into_any_element(),
        right: right.into_any_element(),
        attached: None,
        density: None,
        pad_top: None,
        pad_bottom: None,
        pad_x: None,
        gap: None,
        flex_none: false,
    }
}

impl ToolbarRow {
    #[must_use]
    pub fn attached(mut self, palette: &ForgePalette) -> Self {
        self.attached = Some((palette.elevated, palette.border_regular));
        self
    }

    #[must_use]
    pub fn density(mut self, density: Density) -> Self {
        self.density = Some(density);
        self
    }

    #[must_use]
    pub fn py(mut self, pad: impl Into<AbsoluteLength>) -> Self {
        let pad = pad.into();
        self.pad_top = Some(pad);
        self.pad_bottom = Some(pad);
        self
    }

    #[must_use]
    pub fn pb(mut self, pad: impl Into<AbsoluteLength>) -> Self {
        self.pad_bottom = Some(pad.into());
        self
    }

    #[must_use]
    pub fn px(mut self, pad: impl Into<AbsoluteLength>) -> Self {
        self.pad_x = Some(pad.into());
        self
    }

    #[must_use]
    pub fn gap(mut self, gap: impl Into<AbsoluteLength>) -> Self {
        self.gap = Some(gap.into());
        self
    }

    #[must_use]
    pub fn flex_none(mut self) -> Self {
        self.flex_none = true;
        self
    }
}

impl RenderOnce for ToolbarRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let d = self.density.unwrap_or_else(|| cx.density());
        let attached = self.attached.is_some();
        let default_v = if attached {
            spacing(Spacing::Xs, d)
        } else {
            Rems::ZERO
        };
        let default_x = if attached {
            spacing(Spacing::Md, d)
        } else {
            Rems::ZERO
        };

        let mut root = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(spacing(Spacing::Sm, d))
            .gap_y(spacing(Spacing::Xs, d))
            .pt(self.pad_top.unwrap_or(default_v.into()))
            .pb(self.pad_bottom.unwrap_or(default_v.into()))
            .px(self.pad_x.unwrap_or(default_x.into()));

        if self.flex_none {
            root = root.flex_none();
        }
        if let Some(gap) = self.gap {
            root = root.gap(gap);
        }
        if let Some((bg, border)) = self.attached {
            root = root.bg(bg).border_b(BORDER_THIN).border_color(border);
        }

        root.child(
            div()
                .flex_1()
                .min_w(LEFT_SLOT_MIN_W)
                .overflow_hidden()
                .child(self.left),
        )
        .child(div().flex_none().max_w_full().ml_auto().child(self.right))
    }
}
