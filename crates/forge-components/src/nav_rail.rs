use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::key_activation::KeyActivated;
use crate::palette::ForgePalette;
use crate::presentation::ActivePresentation;
use crate::tokens::{BORDER_THIN, Density, FONT_MICRO, Radius, Spacing, radius, scaled, spacing};
use crate::tooltip::tooltip_builder;

pub const NAV_RAIL_WIDTH: Pixels = px(52.0);

const ITEM_PAD_V: Pixels = px(8.0);
const ITEM_MB: Pixels = px(2.0);
const CAPTION_GAP: Pixels = px(2.0);
const MARKER_INSET: Pixels = px(5.0);

type RailClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct NavRailItem {
    id: ElementId,
    glyph: AnyElement,
    label: SharedString,
    active: bool,
    caption: Option<SharedString>,
    marker: Option<AnyElement>,
    on_click: Option<RailClick>,
    palette: ForgePalette,
}

pub fn nav_rail_item(
    id: impl Into<ElementId>,
    glyph: impl IntoElement,
    label: impl Into<SharedString>,
    active: bool,
    palette: &ForgePalette,
) -> NavRailItem {
    NavRailItem {
        id: id.into(),
        glyph: glyph.into_any_element(),
        label: label.into(),
        active,
        caption: None,
        marker: None,
        on_click: None,
        palette: *palette,
    }
}

impl NavRailItem {
    #[must_use]
    pub fn caption(mut self, caption: Option<SharedString>) -> Self {
        self.caption = caption;
        self
    }

    #[must_use]
    pub fn marker(mut self, marker: Option<AnyElement>) -> Self {
        self.marker = marker;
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

impl RenderOnce for NavRailItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let d = cx.density();
        let palette = self.palette;
        let hover_bg = palette.elevated;
        let mut item = div()
            .id(self.id)
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(scaled(CAPTION_GAP, d))
            .py(scaled(ITEM_PAD_V, d))
            .mb(scaled(ITEM_MB, d))
            .rounded(radius(Radius::Sm))
            .cursor_pointer()
            .tooltip(tooltip_builder(self.label))
            .key_activated(palette.text_primary)
            .child(self.glyph);
        if let Some(caption) = self.caption {
            item = item.child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_MICRO)
                    .text_color(palette.text_faint)
                    .child(caption),
            );
        }
        if let Some(marker) = self.marker {
            item = item.child(
                div()
                    .absolute()
                    .top(scaled(MARKER_INSET, d))
                    .right(scaled(MARKER_INSET, d))
                    .child(marker),
            );
        }
        item = if self.active {
            item.bg(palette.surface_overlay)
        } else {
            item.hover(move |style| style.bg(hover_bg))
        };
        if let Some(handler) = self.on_click {
            item = item.on_click(handler);
        }
        item
    }
}

pub fn nav_rail_divider(palette: &ForgePalette, density: Density) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .mx(spacing(Spacing::Xs, density))
        .my(spacing(Spacing::Xs, density))
        .h(BORDER_THIN)
        .bg(palette.border_regular)
}
