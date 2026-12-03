use crate::{ActivePresentation, FONT_META};
use gpui::{
    AbsoluteLength, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Rems, RenderOnce, Rgba, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use crate::icons::{Icon, icon};
use crate::key_activation::KeyActivated;
use crate::palette::{ForgePalette, with_alpha};
use crate::tokens::{BORDER_THIN, DISABLED_OPACITY, design_rems, scaled};

type SegClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

const SEG_PAD_V: Pixels = px(5.0);
const SEG_PAD_H: Pixels = px(11.0);
const SEG_FS: Rems = FONT_META;
const SEG_RADIUS: Rems = design_rems(5.0);
const GROUP_RADIUS: Rems = design_rems(7.0);
const GROUP_PAD: Pixels = px(2.0);
const SEG_GLYPH_GAP: Pixels = px(5.0);
const HOVER_ALPHA: f32 = 0.06;

pub struct Segment {
    id: ElementId,
    label: SharedString,
    active: bool,
    disabled: bool,
    glyph: Option<Icon>,
    on_click: SegClick,
}

pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Segment {
    Segment {
        id: id.into(),
        label: label.into(),
        active,
        disabled: false,
        glyph: None,
        on_click: Box::new(handler),
    }
}

impl Segment {
    #[must_use]
    pub fn icon(mut self, glyph: Icon) -> Self {
        self.glyph = Some(glyph);
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(IntoElement)]
pub struct SegmentedControl {
    segments: Vec<Segment>,
    joined: bool,
    wrap_gap: AbsoluteLength,
    group_radius: AbsoluteLength,
    group_border: Rgba,
    group_bg: Rgba,
    active_bg: Rgba,
    active_fg: Rgba,
    inactive_fg: Rgba,
    disabled_fg: Rgba,
    hover_bg: Rgba,
    seg_radius: AbsoluteLength,
    seg_fs: AbsoluteLength,
    glyph_active: Option<Rgba>,
    glyph_idle: Rgba,
}

pub fn segmented(segments: Vec<Segment>, palette: &ForgePalette) -> SegmentedControl {
    SegmentedControl {
        segments,
        joined: true,
        wrap_gap: px(0.0).into(),
        group_radius: GROUP_RADIUS.into(),
        group_border: palette.surface_overlay,
        group_bg: palette.shell,
        active_bg: palette.brand,
        active_fg: palette.shell,
        inactive_fg: palette.text_secondary,
        disabled_fg: palette.text_faint,
        hover_bg: with_alpha(palette.border_regular, HOVER_ALPHA),
        seg_radius: SEG_RADIUS.into(),
        seg_fs: SEG_FS.into(),
        glyph_active: None,
        glyph_idle: palette.text_faint,
    }
}

impl SegmentedControl {
    #[must_use]
    pub fn wrap(mut self, gap: impl Into<AbsoluteLength>) -> Self {
        self.joined = false;
        self.wrap_gap = gap.into();
        self
    }

    #[must_use]
    pub fn subtle(mut self, palette: &ForgePalette) -> Self {
        self.active_bg = palette.surface_overlay;
        self.active_fg = palette.text_primary;
        self.glyph_active.get_or_insert(palette.brand);
        self
    }

    #[must_use]
    pub fn accent(mut self, accent: Rgba) -> Self {
        self.glyph_active = Some(accent);
        self
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let density = cx.density();
        let glyph_active = self.glyph_active.unwrap_or(self.active_fg);
        let mut container = if self.joined {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .p(scaled(GROUP_PAD, density))
                .rounded(self.group_radius)
                .border(BORDER_THIN)
                .border_color(self.group_border)
                .bg(self.group_bg)
        } else {
            div().flex().flex_row().flex_wrap().gap(self.wrap_gap)
        };

        for seg in self.segments {
            let fg = match (seg.disabled, seg.active) {
                (true, _) => self.disabled_fg,
                (false, true) => self.active_fg,
                (false, false) => self.inactive_fg,
            };
            let weight = if seg.active {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            };
            let glyph = seg.glyph.map(|glyph| {
                let tint = match (seg.disabled, seg.active) {
                    (true, _) => self.disabled_fg,
                    (false, true) => glyph_active,
                    (false, false) => self.glyph_idle,
                };
                icon(glyph, self.seg_fs, tint)
            });
            let mut chip = div()
                .id(seg.id)
                .flex()
                .items_center()
                .gap(scaled(SEG_GLYPH_GAP, density))
                .py(scaled(SEG_PAD_V, density))
                .px(scaled(SEG_PAD_H, density))
                .rounded(self.seg_radius)
                .font_family(cx.body_family())
                .font_weight(weight)
                .text_size(self.seg_fs)
                .text_color(fg)
                .children(glyph)
                .child(seg.label);
            if seg.active {
                chip = chip.bg(self.active_bg);
            } else if !seg.disabled {
                let hover = self.hover_bg;
                chip = chip.hover(move |s| s.bg(hover));
            }
            if seg.disabled {
                chip = chip.opacity(DISABLED_OPACITY);
            } else {
                chip = chip
                    .key_activated(fg)
                    .cursor_pointer()
                    .on_click(seg.on_click);
            }
            container = container.child(chip);
        }

        container
    }
}
