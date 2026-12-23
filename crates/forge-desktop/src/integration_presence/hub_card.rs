use forge_components::Density;
use forge_components::FONT_LABEL;
use forge_components::FONT_META;
use forge_components::FONT_SM;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use std::sync::Arc;

use gpui::{
    AbsoluteLength, AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Pixels, Rems, RenderOnce, Rgba, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use forge_components::ForgePalette;
use forge_components::tr;

use crate::integration_presence::integration_lifecycle::CardStatus;
use forge_components::status_dot;
use forge_components::tooltip_builder;
use forge_components::{
    ActivePresentation, BORDER_THIN, FONT_SECTION_LABEL, FONT_XXS, KeyActivated, Radius, radius,
    scaled,
};
use forge_components::{
    Button, Icon, ghost_button_with_icon, icon, primary_button_with_icon, spinner,
};

const HUB_CARD_HEIGHT: Rems = design_rems(158.0);
const CARD_PAD_TOP: Pixels = px(14.0);
const CARD_PAD_BOTTOM: Pixels = px(12.0);

const HEADER_GAP: Pixels = px(12.0);
const TITLE_GAP: Pixels = px(8.0);
const TITLE_MB: Rems = design_rems(3.0);
const TITLE_SIZE: Rems = FONT_SM;
const DESC_SIZE: Rems = FONT_LABEL;
const DESC_LINE: Rems = design_rems(16.0);
const DESC_LINES: usize = 2;

pub(crate) const HUB_TILE_SIZE: Rems = design_rems(40.0);
const TILE_CORNER_DIVISOR: f32 = 4.0;
const TILE_GLYPH_DIVISOR: f32 = 2.0;

const NOTE_HEIGHT: Rems = design_rems(20.0);
const NOTE_MT: Rems = design_rems(8.0);
const NOTE_ICON: Rems = design_rems(11.0);
const NOTE_SIZE: Rems = FONT_META;

const FOOTER_HEIGHT: Rems = design_rems(36.0);
const FOOTER_PAD_TOP: Pixels = px(9.0);
const FOOTER_GAP: Pixels = px(8.0);

const BADGE_SIZE: Rems = FONT_SECTION_LABEL;
const BADGE_PAD_V: Pixels = px(1.0);
const BADGE_RADIUS: Rems = design_rems(8.0);
const BADGE_GLYPH: Rems = design_rems(10.0);
const BADGE_DOT: Rems = design_rems(5.0);

const COMPACT_SIZE: Rems = FONT_META;
const COMPACT_ICON: Rems = design_rems(11.0);
const COMPACT_ICON_ONLY: Rems = design_rems(12.0);
const COMPACT_GAP: Pixels = px(5.0);
const COMPACT_PAD_V: Pixels = px(3.0);
const GHOST_PAD_H: Pixels = px(9.0);
const ICON_ONLY_PAD_V: Rems = design_rems(4.0);
const ICON_ONLY_PAD_H: Rems = design_rems(6.0);

const SECTION_BLURB_SIZE: Rems = FONT_META;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub(crate) enum HubTileGlyph {
    Letter(SharedString),
    Icon(Icon),
}

pub(crate) fn hub_tile(
    glyph: HubTileGlyph,
    color: Rgba,
    muted: bool,
    size: Rems,
    palette: &ForgePalette,
    cx: &App,
) -> impl IntoElement {
    let frame = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(size)
        .rounded(size / TILE_CORNER_DIVISOR);
    let glyph_size = size / TILE_GLYPH_DIVISOR;
    match glyph {
        HubTileGlyph::Letter(letter) => {
            let (bg, fg) = if muted {
                (palette.surface_overlay, palette.text_faint)
            } else {
                (color, palette.shell)
            };
            frame
                .bg(bg)
                .font_family(cx.body_family())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(glyph_size)
                .text_color(fg)
                .child(letter)
        }
        HubTileGlyph::Icon(glyph) => {
            let tint = if muted { palette.text_faint } else { color };
            frame
                .bg(palette.surface_overlay)
                .child(icon(glyph, glyph_size, tint))
        }
    }
}

pub(crate) enum BadgeMarker {
    None,
    Dot(Rgba),
    Glyph(Icon),
    Spinner,
}

pub(crate) fn lifecycle_badge(
    marker: BadgeMarker,
    label: impl Into<SharedString>,
    color: Rgba,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let mut row = div()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xxs, density))
        .py(scaled(BADGE_PAD_V, density))
        .px(spacing(Spacing::Xs, density))
        .rounded(BADGE_RADIUS)
        .bg(palette.surface_overlay)
        .font_family(cx.body_family())
        .font_weight(FontWeight::MEDIUM)
        .text_size(BADGE_SIZE)
        .text_color(color);
    row = match marker {
        BadgeMarker::None => row,
        BadgeMarker::Dot(dot) => row.child(status_dot(dot, BADGE_DOT)),
        BadgeMarker::Glyph(glyph) => row.child(icon(glyph, BADGE_GLYPH, color)),
        BadgeMarker::Spinner => row.child(spinner(Icon::Loader2, BADGE_GLYPH, color)),
    };
    row.child(div().min_w_0().truncate().child(label.into()))
}

pub(crate) struct HubNote {
    glyph: Icon,
    tint: Rgba,
    text: SharedString,
    emphasized: bool,
    tooltip: Option<SharedString>,
    action: Option<AnyElement>,
}

pub(crate) fn hub_note(glyph: Icon, tint: Rgba, text: impl Into<SharedString>) -> HubNote {
    HubNote {
        glyph,
        tint,
        text: text.into(),
        emphasized: false,
        tooltip: None,
        action: None,
    }
}

impl HubNote {
    #[must_use]
    pub(crate) fn emphasized(mut self) -> Self {
        self.emphasized = true;
        self
    }

    #[must_use]
    pub(crate) fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    #[must_use]
    pub(crate) fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

#[derive(IntoElement)]
pub(crate) struct HubCard {
    id: ElementId,
    muted: bool,
    tile: Option<AnyElement>,
    title: SharedString,
    badge: Option<AnyElement>,
    description: SharedString,
    trailing: Option<AnyElement>,
    note: Option<HubNote>,
    footer_left: Option<AnyElement>,
    footer_actions: Vec<AnyElement>,
    on_click: Option<ClickHandler>,
    palette: ForgePalette,
}

pub(crate) fn hub_card(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    palette: &ForgePalette,
) -> HubCard {
    HubCard {
        id: id.into(),
        muted: false,
        tile: None,
        title: title.into(),
        badge: None,
        description: description.into(),
        trailing: None,
        note: None,
        footer_left: None,
        footer_actions: Vec::new(),
        on_click: None,
        palette: *palette,
    }
}

impl HubCard {
    #[must_use]
    pub(crate) fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    #[must_use]
    pub(crate) fn tile(mut self, tile: impl IntoElement) -> Self {
        self.tile = Some(tile.into_any_element());
        self
    }

    #[must_use]
    pub(crate) fn badge(mut self, badge: impl IntoElement) -> Self {
        self.badge = Some(badge.into_any_element());
        self
    }

    #[must_use]
    pub(crate) fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    #[must_use]
    pub(crate) fn note(mut self, note: Option<HubNote>) -> Self {
        self.note = note;
        self
    }

    #[must_use]
    pub(crate) fn footer_left(mut self, el: impl IntoElement) -> Self {
        self.footer_left = Some(el.into_any_element());
        self
    }

    #[must_use]
    pub(crate) fn footer_action(mut self, el: impl IntoElement) -> Self {
        self.footer_actions.push(el.into_any_element());
        self
    }

    #[must_use]
    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    fn render_header(&mut self, density: Density, cx: &App) -> AnyElement {
        let palette = &self.palette;
        let title_color = if self.muted {
            palette.text_secondary
        } else {
            palette.text_primary
        };
        let title_row = div()
            .flex()
            .items_center()
            .gap(scaled(TITLE_GAP, density))
            .mb(TITLE_MB)
            .overflow_hidden()
            .child(
                div()
                    .flex_shrink_0()
                    .max_w_full()
                    .truncate()
                    .font_family(cx.body_family())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(TITLE_SIZE)
                    .text_color(title_color)
                    .child(self.title.clone()),
            )
            .children(self.badge.take());
        let description = div()
            .h(DESC_LINE * DESC_LINES as f32)
            .overflow_hidden()
            .font_family(cx.body_family())
            .text_size(DESC_SIZE)
            .line_height(DESC_LINE)
            .text_color(palette.text_muted)
            .line_clamp(DESC_LINES)
            .child(self.description.clone());
        div()
            .flex()
            .items_start()
            .gap(scaled(HEADER_GAP, density))
            .children(self.tile.take())
            .child(div().flex_1().min_w_0().child(title_row).child(description))
            .children(self.trailing.take())
            .into_any_element()
    }

    fn render_note(&mut self, density: Density, cx: &App) -> AnyElement {
        let mut row = div()
            .id(ElementId::NamedChild(
                Arc::new(self.id.clone()),
                SharedString::new_static("note"),
            ))
            .h(NOTE_HEIGHT)
            .mt(NOTE_MT)
            .flex_none()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .min_w_0();
        if let Some(note) = self.note.take() {
            let ink = if note.emphasized {
                self.palette.text_primary
            } else {
                self.palette.text_muted
            };
            if let Some(full) = note.tooltip {
                row = row.tooltip(tooltip_builder(full));
            }
            row = row
                .child(icon(note.glyph, NOTE_ICON, note.tint))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(cx.body_family())
                        .text_size(NOTE_SIZE)
                        .text_color(ink)
                        .child(note.text),
                )
                .children(note.action);
        }
        row.into_any_element()
    }

    fn render_footer(&mut self, density: Density) -> AnyElement {
        div()
            .mt_auto()
            .h(FOOTER_HEIGHT)
            .pt(scaled(FOOTER_PAD_TOP, density))
            .flex_none()
            .flex()
            .items_center()
            .gap(scaled(FOOTER_GAP, density))
            .border_t(BORDER_THIN)
            .border_color(self.palette.border_regular)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .children(self.footer_left.take()),
            )
            .children(std::mem::take(&mut self.footer_actions))
            .into_any_element()
    }
}

impl RenderOnce for HubCard {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let density = cx.density();
        let header = self.render_header(density, cx);
        let note = self.render_note(density, cx);
        let footer = self.render_footer(density);
        let bg = if self.muted {
            self.palette.shell
        } else {
            self.palette.elevated
        };
        let hover_border = self.palette.border_input;
        let mut frame = div()
            .id(self.id.clone())
            .h(HUB_CARD_HEIGHT)
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .pt(scaled(CARD_PAD_TOP, density))
            .px(spacing(Spacing::Md, density))
            .pb(scaled(CARD_PAD_BOTTOM, density))
            .bg(bg)
            .border(BORDER_THIN)
            .border_color(self.palette.border_regular)
            .rounded(radius(Radius::Md))
            .child(header)
            .child(note)
            .child(footer);
        if let Some(handler) = self.on_click.take() {
            frame = frame
                .cursor_pointer()
                .hover(move |s| s.border_color(hover_border))
                .key_activated(cx.palette().text_primary)
                .on_click(handler);
        }
        frame
    }
}

pub(crate) enum CompactTone {
    Ghost,
    Primary,
}

pub(crate) fn compact_button(
    tone: CompactTone,
    glyph: Icon,
    label: Option<SharedString>,
    palette: &ForgePalette,
    density: Density,
) -> Button {
    let text = label.clone().unwrap_or_default();
    let (button, glyph_size, pad_v, pad_h): (Button, Rems, AbsoluteLength, AbsoluteLength) =
        match (tone, label.is_some()) {
            (CompactTone::Primary, _) => (
                primary_button_with_icon(glyph, text, palette).weight(FontWeight::MEDIUM),
                COMPACT_ICON,
                scaled(COMPACT_PAD_V, density).into(),
                spacing(Spacing::Sm, density).into(),
            ),
            (CompactTone::Ghost, true) => (
                ghost_button_with_icon(glyph, text, palette),
                COMPACT_ICON,
                scaled(COMPACT_PAD_V, density).into(),
                scaled(GHOST_PAD_H, density).into(),
            ),
            (CompactTone::Ghost, false) => (
                ghost_button_with_icon(glyph, text, palette),
                COMPACT_ICON_ONLY,
                ICON_ONLY_PAD_V.into(),
                ICON_ONLY_PAD_H.into(),
            ),
        };
    button
        .label(label)
        .text_size(COMPACT_SIZE)
        .glyph_size(glyph_size)
        .padding(pad_v, pad_h)
        .gap(scaled(COMPACT_GAP, density))
}

pub(crate) fn keeping_card_click(
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        cx.stop_propagation();
        handler(event, window, cx);
    }
}

pub(crate) fn hub_section_header(
    label: impl Into<SharedString>,
    blurb: impl Into<SharedString>,
    count: Option<SharedString>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Sm, density))
        .mb(spacing(Spacing::Sm, density))
        .child(
            div()
                .flex_none()
                .font_family(cx.mono_family())
                .text_size(FONT_SECTION_LABEL)
                .text_color(palette.text_muted)
                .child(SharedString::from(label.to_uppercase())),
        )
        .child(
            div()
                .flex_none()
                .font_family(cx.body_family())
                .text_size(SECTION_BLURB_SIZE)
                .text_color(palette.text_faint)
                .child(blurb.into()),
        )
        .child(div().flex_1().h(BORDER_THIN).bg(palette.border_regular))
        .children(count.map(|count| {
            div()
                .flex_none()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .text_color(palette.text_faint)
                .child(count)
        }))
}

pub(crate) fn card_status_badge(
    status: &CardStatus,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let (marker, label, color) = match status {
        CardStatus::Disabled => (
            BadgeMarker::Dot(palette.text_extreme_faint),
            tr!("integration_status_disabled"),
            palette.text_faint,
        ),
        CardStatus::Starting => (
            BadgeMarker::Spinner,
            tr!("integration_status_starting"),
            palette.brand,
        ),
        CardStatus::Stopping => (
            BadgeMarker::Spinner,
            tr!("integration_status_stopping"),
            palette.text_muted,
        ),
        CardStatus::Failed(_) => (
            BadgeMarker::Glyph(Icon::AlertCircle),
            tr!("integration_status_failed"),
            palette.danger,
        ),
        CardStatus::Active => (
            BadgeMarker::Dot(palette.success),
            tr!("integration_status_active"),
            palette.success,
        ),
        CardStatus::Connected => (
            BadgeMarker::Dot(palette.success),
            tr!("integration_status_connected"),
            palette.success,
        ),
        CardStatus::NotConnected => (
            BadgeMarker::Dot(palette.warning),
            tr!("integration_status_not_connected"),
            palette.warning,
        ),
    };
    lifecycle_badge(marker, label, color, palette, density, cx).into_any_element()
}
