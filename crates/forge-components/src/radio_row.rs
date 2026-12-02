use gpui::{
    AbsoluteLength, AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement,
    ParentElement, Pixels, Rems, RenderOnce, Rgba, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use crate::ActivePresentation;
use crate::key_activation::KeyActivated;
use crate::palette::ForgePalette;
use crate::tokens::{
    BORDER_THIN, DISABLED_OPACITY, Density, FONT_SM, FONT_XXS, Radius, Spacing, design_rems,
    radius, scaled, spacing,
};

type RowClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

const DOT_TOP_NUDGE: Rems = design_rems(1.0);
const DOT_SIZE: Rems = design_rems(15.0);
const DOT_INNER: Rems = design_rems(7.0);
const DOT_BORDER: Rems = design_rems(1.5);
const ROW_PAD_X: Pixels = px(11.0);
const ROW_PAD_Y: Pixels = px(9.0);

#[derive(IntoElement)]
pub struct RadioRow {
    id: ElementId,
    selected: bool,
    disabled: bool,
    align_start: bool,
    accent: Rgba,
    dot_size: AbsoluteLength,
    dot_inner: AbsoluteLength,
    dot_border_width: AbsoluteLength,
    dot_unselected: Rgba,
    gap: Option<AbsoluteLength>,
    padding: Option<(AbsoluteLength, AbsoluteLength)>,
    corner_radius: AbsoluteLength,
    row_border_selected: AbsoluteLength,
    row_border_unselected: AbsoluteLength,
    row_border_color: Rgba,
    row_bg_selected: Rgba,
    row_bg_unselected: Rgba,
    disabled_opacity: f32,
    content: AnyElement,
    on_click: Option<RowClick>,
}

pub fn radio_row(
    id: impl Into<ElementId>,
    selected: bool,
    accent: Rgba,
    content: impl IntoElement,
    palette: &ForgePalette,
) -> RadioRow {
    RadioRow {
        id: id.into(),
        selected,
        disabled: false,
        align_start: false,
        accent,
        dot_size: DOT_SIZE.into(),
        dot_inner: DOT_INNER.into(),
        dot_border_width: DOT_BORDER.into(),
        dot_unselected: palette.border_regular,
        gap: None,
        padding: None,
        corner_radius: radius(Radius::Sm).into(),
        row_border_selected: BORDER_THIN.into(),
        row_border_unselected: BORDER_THIN.into(),
        row_border_color: palette.border_regular,
        row_bg_selected: palette.surface_overlay,
        row_bg_unselected: palette.shell,
        disabled_opacity: DISABLED_OPACITY,
        content: content.into_any_element(),
        on_click: None,
    }
}

pub fn radio_row_label(
    label: impl Into<SharedString>,
    hint: Option<SharedString>,
    selected: bool,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let label_color = if selected {
        palette.text_primary
    } else {
        palette.text_secondary
    };

    let mut row = div()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Sm, density))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(FONT_SM)
                .text_color(label_color)
                .child(label.into()),
        );

    if let Some(hint) = hint {
        row = row.child(
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .text_color(palette.text_faint)
                .child(hint),
        );
    }

    row.into_any_element()
}

impl RadioRow {
    #[must_use]
    pub fn dot_metrics(
        mut self,
        size: impl Into<AbsoluteLength>,
        inner: impl Into<AbsoluteLength>,
        border_width: impl Into<AbsoluteLength>,
    ) -> Self {
        self.dot_size = size.into();
        self.dot_inner = inner.into();
        self.dot_border_width = border_width.into();
        self
    }

    #[must_use]
    pub fn dot_unselected(mut self, color: Rgba) -> Self {
        self.dot_unselected = color;
        self
    }

    #[must_use]
    pub fn align_start(mut self) -> Self {
        self.align_start = true;
        self
    }

    #[must_use]
    pub fn gap(mut self, gap: impl Into<AbsoluteLength>) -> Self {
        self.gap = Some(gap.into());
        self
    }

    #[must_use]
    pub fn padding(mut self, x: impl Into<AbsoluteLength>, y: impl Into<AbsoluteLength>) -> Self {
        self.padding = Some((x.into(), y.into()));
        self
    }

    #[must_use]
    pub fn corner_radius(mut self, radius: impl Into<AbsoluteLength>) -> Self {
        self.corner_radius = radius.into();
        self
    }

    #[must_use]
    pub fn row_border(
        mut self,
        selected_width: impl Into<AbsoluteLength>,
        unselected_width: impl Into<AbsoluteLength>,
    ) -> Self {
        self.row_border_selected = selected_width.into();
        self.row_border_unselected = unselected_width.into();
        self
    }

    #[must_use]
    pub fn row_border_color(mut self, color: Rgba) -> Self {
        self.row_border_color = color;
        self
    }

    #[must_use]
    pub fn background(mut self, selected: Rgba, unselected: Rgba) -> Self {
        self.row_bg_selected = selected;
        self.row_bg_unselected = unselected;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for RadioRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let density = cx.density();
        let gap = self
            .gap
            .unwrap_or_else(|| spacing(Spacing::Sm, density).into());
        let (pad_x, pad_y) = self.padding.unwrap_or_else(|| {
            (
                scaled(ROW_PAD_X, density).into(),
                scaled(ROW_PAD_Y, density).into(),
            )
        });
        let mut dot = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .size(self.dot_size)
            .rounded(radius(Radius::Pill))
            .border(self.dot_border_width)
            .border_color(if self.selected {
                self.accent
            } else {
                self.dot_unselected
            });
        if self.selected {
            dot = dot.child(
                div()
                    .size(self.dot_inner)
                    .rounded(radius(Radius::Pill))
                    .bg(self.accent),
            );
        }
        if self.align_start {
            dot = dot.mt(DOT_TOP_NUDGE);
        }

        let mut row = div()
            .id(self.id)
            .flex()
            .gap(gap)
            .px(pad_x)
            .py(pad_y)
            .rounded(self.corner_radius)
            .bg(if self.selected {
                self.row_bg_selected
            } else {
                self.row_bg_unselected
            })
            .border(if self.selected {
                self.row_border_selected
            } else {
                self.row_border_unselected
            })
            .border_color(if self.selected {
                self.accent
            } else {
                self.row_border_color
            })
            .child(dot)
            .child(self.content);

        row = if self.align_start {
            row.items_start()
        } else {
            row.items_center()
        };

        if self.disabled {
            row.opacity(self.disabled_opacity).into_any_element()
        } else if let Some(handler) = self.on_click {
            row.cursor_pointer()
                .key_activated(cx.palette().text_primary)
                .on_click(handler)
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }
}
