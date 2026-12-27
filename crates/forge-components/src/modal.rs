use crate::focus_reveal::OverflowRevealingFocus;
use crate::key_activation::KeyActivated;
use crate::presentation::ActivePresentation;
use gpui::{
    AbsoluteLength, AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Rems, RenderOnce, Rgba, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::icons::{Icon, icon, spinner};
use crate::overlay::confine_tab;
use crate::palette::{ForgePalette, with_alpha};
use crate::tokens::{
    BORDER_THIN, Density, FONT_MD, FONT_XS, ModalSize, Radius, Spacing, at_window_rem, design_rems,
    modal_width, radius, scaled, spacing,
};

const BODY_ID: &str = "forge-modal-body";
const HEADER_TILE: Rems = design_rems(28.0);
const HEADER_TILE_ICON: Rems = design_rems(15.0);
const TITLE_GAP: Pixels = px(2.0);
const ALERT_TILE: Rems = design_rems(36.0);
const ALERT_TILE_ALPHA: f32 = 0.12;
type CloseHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Modal {
    title: SharedString,
    subtitle: Option<SharedString>,
    title_slot: Option<AnyElement>,
    body: AnyElement,
    pad_body: bool,
    body_scrolls_itself: bool,
    has_header: bool,
    footer: Option<AnyElement>,
    footer_in_band: bool,
    keeps_focus_on_press: bool,
    header_icon: Option<(Icon, Rgba)>,
    tile_size: Option<(AbsoluteLength, AbsoluteLength)>,
    size: ModalSize,
    width_override: Option<AbsoluteLength>,
    close_id: Option<ElementId>,
    on_close: Option<CloseHandler>,
    card_bg: Rgba,
    footer_bg: Rgba,
    border: Rgba,
    tile_bg: Rgba,
    title_color: Rgba,
    subtitle_color: Rgba,
    close_color: Rgba,
    close_hover: Rgba,
}

pub fn modal(
    title: impl Into<SharedString>,
    body: impl IntoElement,
    palette: &ForgePalette,
) -> Modal {
    Modal {
        title: title.into(),
        subtitle: None,
        title_slot: None,
        body: body.into_any_element(),
        pad_body: true,
        body_scrolls_itself: false,
        has_header: true,
        footer: None,
        footer_in_band: true,
        keeps_focus_on_press: false,
        header_icon: None,
        tile_size: None,
        size: ModalSize::Md,
        width_override: None,
        close_id: None,
        on_close: None,
        card_bg: palette.elevated,
        footer_bg: palette.shell,
        border: palette.border_regular,
        tile_bg: palette.surface_overlay,
        title_color: palette.text_primary,
        subtitle_color: palette.text_muted,
        close_color: palette.text_faint,
        close_hover: palette.surface_overlay,
    }
}

pub(crate) fn bare_modal(body: impl IntoElement, palette: &ForgePalette) -> Modal {
    let mut card = modal(SharedString::default(), body, palette);
    card.has_header = false;
    card.pad_body = false;
    card
}

pub(crate) fn alert_tile(accent: Rgba, glyph: Rems) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(ALERT_TILE)
        .rounded(radius(Radius::Md))
        .bg(with_alpha(accent, ALERT_TILE_ALPHA))
        .child(icon(Icon::AlertTriangle, glyph, accent))
}

impl Modal {
    #[must_use]
    pub(crate) fn bare_footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self.footer_in_band = false;
        self
    }

    #[must_use]
    pub(crate) fn keeps_focus_on_press(mut self) -> Self {
        self.keeps_focus_on_press = true;
        self
    }

    #[must_use]
    pub(crate) fn frame_border(mut self, color: Rgba) -> Self {
        self.border = color;
        self
    }

    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    #[must_use]
    pub fn title_slot(mut self, slot: impl IntoElement) -> Self {
        self.title_slot = Some(slot.into_any_element());
        self
    }

    #[must_use]
    pub fn header_icon(mut self, glyph: Icon, tint: Rgba) -> Self {
        self.header_icon = Some((glyph, tint));
        self
    }

    #[must_use]
    pub fn header_tile_size(
        mut self,
        tile: impl Into<AbsoluteLength>,
        glyph: impl Into<AbsoluteLength>,
    ) -> Self {
        self.tile_size = Some((tile.into(), glyph.into()));
        self
    }

    #[must_use]
    pub fn flush_body(mut self) -> Self {
        self.pad_body = false;
        self
    }

    #[must_use]
    pub fn body_scrolls_itself(mut self) -> Self {
        self.body_scrolls_itself = true;
        self
    }

    #[must_use]
    pub fn size(mut self, size: ModalSize) -> Self {
        self.size = size;
        self
    }

    #[must_use]
    pub fn width(mut self, width: impl Into<AbsoluteLength>) -> Self {
        self.width_override = Some(width.into());
        self
    }

    #[must_use]
    pub fn footer(mut self, actions: impl IntoElement) -> Self {
        self.footer = Some(actions.into_any_element());
        self
    }

    #[must_use]
    pub fn on_close(
        mut self,
        id: impl Into<ElementId>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.close_id = Some(id.into());
        self.on_close = Some(Box::new(handler));
        self
    }

    fn render_header(&mut self, density: Density, cx: &App) -> AnyElement {
        let mut row = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .py(spacing(Spacing::Sm, density))
            .px(spacing(Spacing::Md, density))
            .border(BORDER_THIN)
            .border_color(self.border);

        if let Some((glyph, tint)) = self.header_icon {
            let (tile, glyph_size) = self
                .tile_size
                .unwrap_or((HEADER_TILE.into(), HEADER_TILE_ICON.into()));
            row = row.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(tile)
                    .rounded(radius(Radius::Sm))
                    .bg(self.tile_bg)
                    .child(icon(glyph, glyph_size, tint)),
            );
        }

        if let Some(slot) = self.title_slot.take() {
            row = row.child(slot);
        } else {
            let mut titles = div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(scaled(TITLE_GAP, density))
                .overflow_hidden()
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(FONT_MD)
                        .text_color(self.title_color)
                        .child(self.title.clone()),
                );
            if let Some(subtitle) = self.subtitle.clone() {
                titles = titles.child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(FONT_XS)
                        .text_color(self.subtitle_color)
                        .child(subtitle),
                );
            }
            row = row.child(titles);
        }

        if let (Some(id), Some(handler)) = (self.close_id.take(), self.on_close.take()) {
            let hover = self.close_hover;
            row = row.child(
                div()
                    .id(id)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .py(spacing(Spacing::Xxs, density))
                    .px(spacing(Spacing::Xs, density))
                    .rounded(radius(Radius::Sm))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .key_activated(self.close_color)
                    .on_click(handler)
                    .child(icon(Icon::X, FONT_MD, self.close_color)),
            );
        }

        row.into_any_element()
    }

    fn render_footer(&mut self, density: Density) -> Option<AnyElement> {
        let footer = self.footer.take()?;
        if !self.footer_in_band {
            return Some(footer);
        }

        let band = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .py(spacing(Spacing::Sm, density))
            .px(spacing(Spacing::Md, density))
            .bg(self.footer_bg)
            .border(BORDER_THIN)
            .border_color(self.border)
            .child(footer);

        Some(band.into_any_element())
    }
}

impl RenderOnce for Modal {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let density = cx.density();
        let scope = window
            .use_state(cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let header = self.has_header.then(|| self.render_header(density, cx));
        let footer = self.render_footer(density);

        let mut body = div().id(BODY_ID).w_full().min_h_0().flex().flex_col();
        if self.pad_body {
            body = body.p(spacing(Spacing::Md, density));
        }
        let body = body.child(std::mem::replace(&mut self.body, div().into_any_element()));
        let body = if self.body_scrolls_itself {
            body.overflow_hidden().into_any_element()
        } else {
            body.overflow_y_revealing_focus().into_any_element()
        };

        let mut frame = confine_tab(div().track_focus(&scope), &scope);
        if self.keeps_focus_on_press {
            frame = frame.on_mouse_down(MouseButton::Left, |_, window, _| {
                window.prevent_default();
            });
        }
        frame
            .flex()
            .flex_col()
            .w(self
                .width_override
                .unwrap_or_else(|| modal_width(self.size).into()))
            .max_h(
                window.viewport_size().height
                    - at_window_rem(spacing(Spacing::Lg, density), window) * 2.0,
            )
            .bg(self.card_bg)
            .rounded(radius(Radius::Lg))
            .overflow_hidden()
            .border(BORDER_THIN)
            .border_color(self.border)
            .children(header)
            .child(body)
            .children(footer)
    }
}

const BUSY_GLYPH: Rems = design_rems(16.0);

pub fn busy_modal(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Modal {
    let body = div()
        .w_full()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Sm, density))
        .child(spinner(Icon::Loader2, BUSY_GLYPH, palette.brand))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_muted)
                .child(detail.into()),
        );
    modal(title, body, palette).size(ModalSize::Sm)
}

#[cfg(test)]
mod tests {
    use gpui::{
        Bounds, Context, Modifiers, Render, ScrollDelta, ScrollEvent, ScrollHandle, TestAppContext,
        VisualTestContext, point, size,
    };

    use super::*;
    use crate::overlay::overlay;
    use crate::palette::FORGE_DEFAULT;
    use crate::test_support::install_presentation;

    const SCROLLER: &str = "modal-test-scroller";
    const CONTENT: &str = "modal-test-content";
    const FOOTER: &str = "modal-test-footer";
    const SCROLLER_MAX_HEIGHT: Pixels = px(5000.0);
    const CONTENT_HEIGHT: Pixels = px(9000.0);
    const WHEEL_STEP: Pixels = px(-120.0);

    #[derive(Clone, Copy)]
    enum Body {
        OneInnerScroller,
        RigidInSelfScrolling,
        RigidInOrdinary,
    }

    struct Host {
        inner: ScrollHandle,
        body: Body,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let content = div()
                .debug_selector(|| CONTENT.to_owned())
                .flex_none()
                .h(CONTENT_HEIGHT);
            let footer = div().debug_selector(|| FOOTER.to_owned()).h(px(30.0));
            let card = match self.body {
                Body::OneInnerScroller => modal(
                    "Scrolling",
                    div()
                        .id("modal-test-scroller")
                        .debug_selector(|| SCROLLER.to_owned())
                        .w_full()
                        .min_h_0()
                        .max_h(SCROLLER_MAX_HEIGHT)
                        .overflow_y_scroll()
                        .track_scroll(&self.inner)
                        .child(content),
                    &FORGE_DEFAULT,
                )
                .body_scrolls_itself(),
                Body::RigidInSelfScrolling => {
                    modal("Scrolling", content, &FORGE_DEFAULT).body_scrolls_itself()
                }
                Body::RigidInOrdinary => modal("Scrolling", content, &FORGE_DEFAULT),
            };
            div()
                .size_full()
                .child(overlay(card.footer(footer), &FORGE_DEFAULT))
        }
    }

    fn mount(cx: &mut TestAppContext, body: Body) -> (ScrollHandle, &mut VisualTestContext) {
        install_presentation(cx);
        let inner = ScrollHandle::new();
        let handle = inner.clone();
        let (_, vcx) = cx.add_window_view(move |_, _| Host {
            inner: handle,
            body,
        });
        vcx.run_until_parked();
        (inner, vcx)
    }

    fn painted(vcx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        vcx.debug_bounds(selector).expect("the element paints")
    }

    fn wheel_down_over(vcx: &mut VisualTestContext, selector: &'static str) {
        let window_center = vcx.update(|window, _| {
            let viewport = window.viewport_size();
            point(viewport.width / 2.0, viewport.height / 2.0)
        });
        let position = painted(vcx, selector)
            .intersect(&Bounds::centered_at(window_center, size(px(4.0), px(4.0))))
            .center();
        vcx.simulate_mouse_move(position, None, Modifiers::none());
        vcx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.0), WHEEL_STEP)),
            ..ScrollEvent::default()
        });
        vcx.run_until_parked();
    }

    mod self_scrolling_body {
        use super::*;

        #[gpui::test]
        fn leaves_wheel_to_its_inner_scroller(cx: &mut TestAppContext) {
            let (inner, vcx) = mount(cx, Body::OneInnerScroller);
            let before = painted(vcx, SCROLLER);

            wheel_down_over(vcx, SCROLLER);

            assert_eq!(inner.offset().y, WHEEL_STEP);
            assert_eq!(painted(vcx, SCROLLER), before);
        }

        #[gpui::test]
        fn fits_scroller_above_footer(cx: &mut TestAppContext) {
            let (_, vcx) = mount(cx, Body::OneInnerScroller);

            let scroller = painted(vcx, SCROLLER);
            let footer = painted(vcx, FOOTER);
            let window_height = vcx.update(|window, _| window.viewport_size().height);

            assert!(
                scroller.bottom() <= footer.top(),
                "{scroller:?} / {footer:?}"
            );
            assert!(footer.bottom() <= window_height, "{footer:?}");
        }

        #[gpui::test]
        fn never_scrolls_rigid_content(cx: &mut TestAppContext) {
            let (_, vcx) = mount(cx, Body::RigidInSelfScrolling);
            let before = painted(vcx, CONTENT);

            wheel_down_over(vcx, CONTENT);

            assert_eq!(painted(vcx, CONTENT), before);
        }
    }

    mod ordinary_body {
        use super::*;

        #[gpui::test]
        fn scrolls_content_taller_than_window(cx: &mut TestAppContext) {
            let (_, vcx) = mount(cx, Body::RigidInOrdinary);
            let before = painted(vcx, CONTENT);

            wheel_down_over(vcx, CONTENT);

            assert_eq!(painted(vcx, CONTENT).top(), before.top() + WHEEL_STEP);
        }
    }
}
