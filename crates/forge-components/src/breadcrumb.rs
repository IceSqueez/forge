use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Rems, RenderOnce, Rgba, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::icons::{Icon, icon};
use crate::key_activation::KeyActivated;
use crate::palette::ForgePalette;
use crate::presentation::ActivePresentation;
use crate::tokens::{BORDER_THIN, Density, FONT_XS, Spacing, design_rems, scaled, spacing};

type CrumbClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

const HOME_ICON_SIZE: Rems = design_rems(13.0);

const SEPARATOR_ICON_SIZE: Rems = design_rems(11.0);

const TRAIL_GAP: Pixels = px(8.0);

const MIN_HEIGHT: Rems = design_rems(40.0);

const TRAIL_MIN_WIDTH: Rems = design_rems(140.0);

pub struct BreadcrumbCrumb {
    label: SharedString,
    id: Option<ElementId>,
    on_click: Option<CrumbClick>,
}

impl BreadcrumbCrumb {
    pub fn leaf(label: impl Into<SharedString>) -> Self {
        BreadcrumbCrumb {
            label: label.into(),
            id: None,
            on_click: None,
        }
    }

    pub fn link(
        label: impl Into<SharedString>,
        id: impl Into<ElementId>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        BreadcrumbCrumb {
            label: label.into(),
            id: Some(id.into()),
            on_click: Some(Box::new(handler)),
        }
    }
}

#[derive(IntoElement)]
pub struct Breadcrumb {
    crumbs: Vec<BreadcrumbCrumb>,
    right: Option<AnyElement>,
    density: Option<Density>,
    shell: Rgba,
    border: Rgba,
    faint: Rgba,
    current: Rgba,
    ancestor: Rgba,
}

pub fn breadcrumb(crumbs: Vec<BreadcrumbCrumb>, palette: &ForgePalette) -> Breadcrumb {
    Breadcrumb {
        crumbs,
        right: None,
        density: None,
        shell: palette.shell,
        border: palette.border_regular,
        faint: palette.text_faint,
        current: palette.text_primary,
        ancestor: palette.text_muted,
    }
}

impl Breadcrumb {
    #[must_use]
    pub fn right(mut self, el: impl IntoElement) -> Self {
        self.right = Some(el.into_any_element());
        self
    }

    #[must_use]
    pub fn density(mut self, density: Density) -> Self {
        self.density = Some(density);
        self
    }
}

impl RenderOnce for Breadcrumb {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let d = self.density.unwrap_or_else(|| cx.density());
        let shell = self.shell;
        let border = self.border;
        let faint = self.faint;
        let current = self.current;
        let ancestor = self.ancestor;
        let crumbs = self.crumbs;
        let right = self.right;

        let last = crumbs.len().saturating_sub(1);

        let mut trail = div()
            .flex_1()
            .min_w(TRAIL_MIN_WIDTH)
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(scaled(TRAIL_GAP, d))
            .child(
                div()
                    .flex_none()
                    .child(icon(Icon::Home, HOME_ICON_SIZE, faint)),
            );

        for (i, crumb) in crumbs.into_iter().enumerate() {
            let ink = if i == last { current } else { ancestor };

            trail = trail.child(div().flex_none().child(icon(
                Icon::ChevronRight,
                SEPARATOR_ICON_SIZE,
                faint,
            )));

            let label = div()
                .min_w_0()
                .truncate()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(ink);

            let label_el = match (crumb.id, crumb.on_click) {
                (Some(id), Some(handler)) => label
                    .debug_selector(|| id.to_string())
                    .id(id)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(current))
                    .key_activated(cx.palette().text_primary)
                    .on_click(handler)
                    .child(crumb.label)
                    .into_any_element(),
                _ => label.child(crumb.label).into_any_element(),
            };

            trail = trail.child(label_el);
        }

        let mut inner = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(spacing(Spacing::Md, d))
            .gap_y(spacing(Spacing::Xs, d))
            .child(trail);
        if let Some(right) = right {
            inner = inner.child(div().flex_none().max_w_full().ml_auto().child(right));
        }

        div()
            .w_full()
            .min_h(MIN_HEIGHT)
            .flex_none()
            .flex()
            .items_center()
            .py(spacing(Spacing::Sm, d))
            .px(spacing(Spacing::Md, d))
            .border_b(BORDER_THIN)
            .border_color(border)
            .bg(shell)
            .child(inner)
    }
}
