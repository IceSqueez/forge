use forge_components::{
    ActivePresentation, BORDER_THIN, Density, ForgePalette, GlyphArt, Icon, Radius, Spacing,
    glyph_art, icon, radius, spacing, tr,
};
use forge_overlay::metrics::{
    ALERT, BRIGHT_INK_RGB, CHAT, FRAME, GOAL, LATEST, SURFACE_RGB, TICKER,
};
use forge_overlay::{
    AxisBound, ElementSizing, PreviewCard, PreviewComposition, PreviewElement, PreviewFont,
    PreviewImageSide, PreviewLabelSide, PreviewLineRole, PreviewMark, PreviewPosition,
    PreviewShape, PreviewTextOverflow, TALLY_SEPARATOR,
};
use gpui::{
    AnyElement, App, Div, FontWeight, HighlightStyle, Hsla, Length, Pixels, Rgba, SharedString,
    Size, StyledText, div, img, prelude::*, px, relative,
};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use super::kind_visuals::accent_color;
use super::preview_stage::{HINT_FS, HINT_GAP, HINT_GLYPH};

const PLACEHOLDER: &str = "-";
const CHANNEL_MAX: f32 = 255.0;
const UNSCALED_TEXT: f32 = 1.0;

const OPAQUE: f32 = 1.0;
const WHOLE_BOX: f32 = 1.0;

#[derive(Clone, Copy)]
pub(super) struct Scale {
    canvas: f32,
    text: f32,
}

impl Scale {
    pub(super) fn new(canvas: f32, text: f32) -> Self {
        Self { canvas, text }
    }

    fn at(self, metric: f32) -> Pixels {
        px(metric * self.canvas)
    }

    fn text_at(self, metric: f32) -> Pixels {
        px(metric * self.canvas * self.text)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ElementPlan {
    sizing: Option<ElementSizing>,
    text_scale: f32,
    room: Option<Size<Pixels>>,
}

impl ElementPlan {
    pub(super) fn of(element: PreviewElement) -> Self {
        let sizing = element.sizing;
        let text_scale = sizing
            .zip(element.text_size)
            .map_or(UNSCALED_TEXT, |(sizing, size)| sizing.text_scale(size));
        Self {
            sizing,
            text_scale,
            room: None,
        }
    }

    pub(super) fn within(self, room: Size<Pixels>) -> Self {
        Self {
            room: Some(room),
            ..self
        }
    }

    pub(super) fn text_scale(self) -> f32 {
        self.text_scale
    }
}

#[derive(Debug)]
struct CardExtent {
    least: Pixels,
    most: Option<Pixels>,
}

fn card_extent(least: u32, most: Option<u32>, room: Pixels, scale: Scale) -> CardExtent {
    let least = scale.at(least as f32).min(room);
    CardExtent {
        least,
        most: most.map(|most| scale.at(most as f32).min(room).max(least)),
    }
}

fn bounded_card(card: Div, bounds: Option<PreviewCard>, plan: ElementPlan, scale: Scale) -> Div {
    let Some((bounds, room)) = bounds.zip(plan.room) else {
        return card;
    };
    let width = card_extent(bounds.min_width, bounds.max_width, room.width, scale);
    let height = card_extent(bounds.min_height, bounds.max_height, room.height, scale);

    card.min_w(width.least)
        .min_h(height.least)
        .when_some(width.most, Div::max_w)
        .when_some(height.most, Div::max_h)
}

fn sized(root: Div, plan: ElementPlan) -> Div {
    let Some(sizing) = plan.sizing else {
        return root;
    };
    let whole_box = || Length::from(relative(WHOLE_BOX));

    let root = match sizing.width {
        Some(AxisBound::Exact) => root.w(whole_box()),
        Some(AxisBound::AtMost | AxisBound::AtMostCardMax) => root.max_w(whole_box()),
        None => root,
    };

    match sizing.height {
        Some(AxisBound::Exact) => root.h(whole_box()),
        Some(AxisBound::AtMost | AxisBound::AtMostCardMax) => root.max_h(whole_box()),
        None => root,
    }
}

pub(super) fn centers_horizontally(shape: PreviewShape) -> bool {
    shape != PreviewShape::MessageFeed
}

pub(super) fn fills_canvas(shape: PreviewShape) -> bool {
    shape == PreviewShape::BorderedFrame
}

pub(super) struct StageGlyphs {
    pub(super) badge: Icon,
    pub(super) icon: Option<GlyphArt>,
    pub(super) image: Option<Arc<Path>>,
}

pub(super) fn render_composition(
    composition: &PreviewComposition,
    plan: ElementPlan,
    scale: Scale,
    glyphs: &StageGlyphs,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let inks = Inks {
        main: accent_color(composition.main_text_color),
        text: accent_color(composition.text_color),
        border: accent_color(composition.border_color),
    };
    let family = match composition.font {
        PreviewFont::Sans => cx.body_family(),
        PreviewFont::Mono => cx.mono_family(),
    };

    match composition.shape {
        PreviewShape::Blank => blank_note(glyphs.badge, family, palette, density),
        PreviewShape::BadgeBanner | PreviewShape::Card => {
            badge_banner(composition, plan, scale, inks, family, glyphs)
        }
        PreviewShape::BorderedFrame => bordered_frame(composition, scale, inks, family),
        PreviewShape::LatestCard => latest_card(composition, plan, scale, inks, family),
        PreviewShape::MessageFeed => message_feed(
            composition,
            plan,
            scale,
            inks,
            family,
            glyphs.image.as_ref(),
        ),
        PreviewShape::ProgressBar => progress_bar(composition, plan, scale, inks, family),
        PreviewShape::Strip => strip(composition, plan, scale, inks, family),
    }
}

struct Inks {
    main: Rgba,
    text: Rgba,
    border: Rgba,
}

fn blank_note(
    badge: Icon,
    family: SharedString,
    palette: &ForgePalette,
    density: Density,
) -> AnyElement {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Sm, density))
        .py(spacing(Spacing::Sm, density))
        .px(spacing(Spacing::Md, density))
        .rounded(radius(Radius::Md))
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .child(
            div()
                .flex_none()
                .child(icon(badge, HINT_GLYPH, palette.text_faint)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(HINT_GAP)
                .font_family(family)
                .text_size(HINT_FS)
                .text_color(palette.text_faint)
                .child(tr!("overlays_preview_audio_silent"))
                .child(tr!("overlays_preview_audio_needs_source")),
        )
        .into_any_element()
}

fn badge_banner(
    composition: &PreviewComposition,
    plan: ElementPlan,
    scale: Scale,
    inks: Inks,
    family: SharedString,
    glyphs: &StageGlyphs,
) -> AnyElement {
    let art = glyphs.icon.as_ref();
    let cut = composition
        .card
        .is_some_and(|card| card.overflow == PreviewTextOverflow::Ellipsis);
    let collapses_empty_parts = composition.shape == PreviewShape::Card;
    let mut lines = div().flex_1().min_w(px(0.0)).flex().flex_col();

    if let Some(text) = line_text(composition, PreviewLineRole::Headline) {
        lines = lines.child(banner_headline(text, scale, inks.main, family.clone(), cut));
    }
    if let Some(text) = line_text(composition, PreviewLineRole::Subline) {
        lines = lines.child(
            div()
                .font_family(family.clone())
                .text_size(scale.text_at(ALERT.subline_size))
                .text_color(inks.text)
                .when(cut, Styled::truncate)
                .child(text),
        );
    }
    if composition.lines.is_empty() && !collapses_empty_parts {
        lines = lines.child(banner_headline(
            PLACEHOLDER.into(),
            scale,
            inks.main,
            family,
            cut,
        ));
    }
    let worded = !composition.lines.is_empty() || !collapses_empty_parts;

    let message = (worded || art.is_some()).then(|| {
        div()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .gap(scale.text_at(ALERT.gap))
            .children(art.map(|art| {
                div().flex_none().child(glyph_art(
                    art,
                    scale.text_at(ALERT.icon_size),
                    inks.border,
                    "overlays-preview-icon",
                ))
            }))
            .when(worded, |message| message.child(lines))
    });

    let picture = composition
        .image
        .zip(glyphs.image.as_ref())
        .map(|(placed, path)| (placed.side, banner_picture(path, placed.height, scale)));
    let stacked = matches!(
        picture,
        Some((PreviewImageSide::Above | PreviewImageSide::Below, _))
    );
    let (leading, trailing) = match picture {
        Some((PreviewImageSide::Below | PreviewImageSide::Right, picture)) => (None, Some(picture)),
        Some((_, picture)) => (Some(picture), None),
        None => (None, None),
    };
    if message.is_none() && leading.is_none() && trailing.is_none() {
        return div().into_any_element();
    }
    let card = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(stacked, |card| card.flex_col())
        .overflow_hidden()
        .gap(scale.text_at(ALERT.gap))
        .py(scale.text_at(ALERT.padding_block))
        .px(scale.text_at(ALERT.padding_inline))
        .rounded(scale.text_at(ALERT.radius))
        .border(scale.at(ALERT.border))
        .border_color(inks.border)
        .bg(composition.surface.map_or_else(
            || surface(ALERT.surface_alpha),
            |chosen| page_color(chosen.rgb, chosen.alpha),
        ))
        .children(leading)
        .children(message)
        .children(trailing);

    bounded_card(sized(card, plan), composition.card, plan, scale).into_any_element()
}

fn banner_picture(path: &Arc<Path>, height: u16, scale: Scale) -> impl IntoElement {
    img(Arc::clone(path))
        .id("overlays-preview-image")
        .flex_none()
        .h(scale.at(f32::from(height)))
}

fn banner_headline(
    text: SharedString,
    scale: Scale,
    ink: Rgba,
    family: SharedString,
    cut: bool,
) -> impl IntoElement {
    div()
        .font_family(family)
        .font_weight(FontWeight::BOLD)
        .text_size(scale.text_at(ALERT.headline_size))
        .text_color(ink)
        .when(cut, Styled::truncate)
        .child(text)
}

fn bordered_frame(
    composition: &PreviewComposition,
    scale: Scale,
    inks: Inks,
    family: SharedString,
) -> AnyElement {
    let headline = line_text(composition, PreviewLineRole::Headline);
    let subline = line_text(composition, PreviewLineRole::Subline);
    let empty = headline.is_none() && subline.is_none();

    let corner = div()
        .flex()
        .items_center()
        .gap(scale.text_at(FRAME.label_gap))
        .py(scale.text_at(FRAME.label_padding_block))
        .px(scale.text_at(FRAME.label_padding_inline))
        .rounded(scale.at(FRAME.label_radius))
        .border(scale.at(FRAME.label_border))
        .border_color(inks.border)
        .bg(surface(FRAME.surface_alpha))
        .font_family(family);

    let corner = corner
        .children(headline.map(|text| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(scale.text_at(FRAME.headline_size))
                .text_color(inks.main)
                .child(text)
        }))
        .children(subline.map(|text| {
            div()
                .font_weight(FontWeight::BOLD)
                .text_size(scale.text_at(FRAME.subline_size))
                .text_color(inks.text)
                .child(text)
        }))
        .when(empty, |label| {
            label.child(
                div()
                    .text_size(scale.text_at(FRAME.headline_size))
                    .text_color(inks.main)
                    .child(PLACEHOLDER),
            )
        });
    let corner = match composition.label {
        Some(label) => corner
            .relative()
            .left(scale.at(f32::from(label.offset_x)))
            .top(scale.at(f32::from(label.offset_y))),
        None => corner,
    };

    let lane = div()
        .absolute()
        .left_0()
        .right_0()
        .px(scale.at(FRAME.label_inset_inline))
        .flex();
    let lane = match composition.label.map(|label| label.side) {
        Some(PreviewLabelSide::Center) => lane.justify_center(),
        Some(PreviewLabelSide::Right) => lane.justify_end(),
        Some(PreviewLabelSide::Left) | None => lane,
    };
    let lane = match composition.position {
        PreviewPosition::Top => lane.top(-scale.text_at(FRAME.label_overhang)),
        PreviewPosition::Center | PreviewPosition::Bottom => {
            lane.bottom(-scale.text_at(FRAME.label_overhang))
        }
    };

    let frame = div()
        .absolute()
        .size_full()
        .rounded(scale.at(FRAME.radius))
        .border(scale.at(FRAME.border))
        .border_color(inks.border);

    div()
        .absolute()
        .top(scale.at(FRAME.inset))
        .left(scale.at(FRAME.inset))
        .right(scale.at(FRAME.inset))
        .bottom(scale.at(FRAME.inset))
        .child(frame)
        .child(lane.child(corner))
        .into_any_element()
}

fn message_feed(
    composition: &PreviewComposition,
    plan: ElementPlan,
    scale: Scale,
    inks: Inks,
    family: SharedString,
    platform_icon: Option<&Arc<Path>>,
) -> AnyElement {
    let author = line_text(composition, PreviewLineRole::Headline);
    let message = line_text(composition, PreviewLineRole::Subline)
        .unwrap_or_else(|| SharedString::from(PLACEHOLDER));
    let badges = line_text(composition, PreviewLineRole::Label);

    let row = div()
        .map(|row| {
            if composition.fit_rows {
                row.self_start().max_w_full()
            } else {
                row.w_full()
            }
        })
        .flex()
        .items_baseline()
        .gap(scale.text_at(CHAT.row_gap))
        .py(scale.text_at(CHAT.row_padding_block))
        .px(scale.text_at(CHAT.row_padding_inline))
        .rounded(scale.text_at(CHAT.row_radius))
        .bg(composition.surface.map_or_else(
            || surface(CHAT.surface_alpha),
            |chosen| page_color(chosen.rgb, chosen.alpha),
        ))
        .children(platform_icon.map(|path| {
            img(Arc::clone(path))
                .id("overlays-preview-platform-icon")
                .flex_none()
                .self_center()
                .h(scale.text_at(CHAT.platform_icon_size))
        }))
        .children(badges.map(|text| {
            div()
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .text_size(scale.text_at(CHAT.badges_size))
                .text_color(inks.text)
                .child(text.to_uppercase())
        }))
        .children(author.map(|name| {
            div()
                .min_w(px(0.0))
                .font_weight(FontWeight::BOLD)
                .text_size(scale.text_at(CHAT.author_size))
                .text_color(author_ink(composition))
                .child(name)
        }))
        .child(
            div()
                .min_w(px(0.0))
                .text_size(scale.text_at(CHAT.message_size))
                .text_color(inks.main)
                .child(message),
        );

    let rows = div()
        .w_full()
        .flex()
        .flex_col()
        .map(|rows| match composition.position {
            PreviewPosition::Top => rows.justify_start(),
            PreviewPosition::Center | PreviewPosition::Bottom => rows.justify_end(),
        })
        .gap(scale.text_at(CHAT.row_gap))
        .overflow_hidden()
        .font_family(family)
        .child(row);

    sized(div().flex_none().flex().child(rows), plan).into_any_element()
}

fn progress_bar(
    composition: &PreviewComposition,
    plan: ElementPlan,
    scale: Scale,
    inks: Inks,
    family: SharedString,
) -> AnyElement {
    let label = line_text(composition, PreviewLineRole::Headline)
        .unwrap_or_else(|| SharedString::from(PLACEHOLDER));
    let figure = line_text(composition, PreviewLineRole::Subline)
        .unwrap_or_else(|| SharedString::from(PLACEHOLDER));

    let track = div()
        .w_full()
        .flex_none()
        .h(scale.text_at(GOAL.track_height))
        .overflow_hidden()
        .rounded(scale.at(GOAL.track_radius))
        .bg(translucent_ink(GOAL.track_wash_alpha))
        .children(
            composition
                .fill
                .map(|share| div().h_full().w(relative(share)).bg(inks.border)),
        );

    let card = div()
        .flex_none()
        .flex()
        .flex_col()
        .justify_center()
        .gap(scale.text_at(GOAL.gap))
        .py(scale.text_at(GOAL.padding_block))
        .px(scale.text_at(GOAL.padding_inline))
        .rounded(scale.text_at(GOAL.radius))
        .border(scale.at(GOAL.border))
        .border_color(inks.border)
        .bg(surface(GOAL.surface_alpha))
        .font_family(family)
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .font_weight(FontWeight::BOLD)
                .text_size(scale.text_at(GOAL.label_size))
                .text_color(inks.main)
                .child(label),
        )
        .child(track)
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(scale.text_at(GOAL.figure_size))
                .text_color(inks.text)
                .child(tally_text(figure)),
        );

    sized(card, plan).into_any_element()
}

fn strip(
    composition: &PreviewComposition,
    plan: ElementPlan,
    scale: Scale,
    inks: Inks,
    family: SharedString,
) -> AnyElement {
    let headline = line_text(composition, PreviewLineRole::Headline)
        .unwrap_or_else(|| SharedString::from(PLACEHOLDER));
    let subline = line_text(composition, PreviewLineRole::Subline);

    let body = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_baseline()
        .gap(scale.text_at(TICKER.gap))
        .overflow_hidden()
        .child(
            div()
                .flex_none()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .text_size(scale.text_at(TICKER.headline_size))
                .text_color(inks.main)
                .child(headline),
        )
        .children(subline.map(|text| {
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(scale.text_at(TICKER.subline_size))
                .text_color(inks.text)
                .child(text)
        }));

    let bar = div()
        .flex_none()
        .w_full()
        .flex()
        .items_center()
        .gap(scale.text_at(TICKER.gap))
        .py(scale.text_at(TICKER.padding_block))
        .px(scale.text_at(TICKER.padding_inline))
        .border_t(scale.at(TICKER.edge_border))
        .border_b(scale.at(TICKER.edge_border))
        .border_color(inks.border)
        .bg(surface(TICKER.surface_alpha))
        .font_family(family)
        .child(
            div()
                .flex_none()
                .w(scale.text_at(TICKER.mark_width))
                .h(scale.text_at(TICKER.mark_height))
                .rounded(scale.text_at(TICKER.mark_radius))
                .bg(inks.border),
        )
        .child(body);

    sized(bar, plan).into_any_element()
}

fn latest_card(
    composition: &PreviewComposition,
    plan: ElementPlan,
    scale: Scale,
    inks: Inks,
    family: SharedString,
) -> AnyElement {
    let headline = line_text(composition, PreviewLineRole::Headline)
        .unwrap_or_else(|| SharedString::from(PLACEHOLDER));
    let subline = line_text(composition, PreviewLineRole::Subline);

    let value = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .items_baseline()
        .overflow_hidden()
        .child(
            div()
                .flex_none()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .text_size(scale.text_at(LATEST.headline_size))
                .text_color(inks.main)
                .child(headline),
        )
        .children(subline.map(|text| {
            div()
                .flex_1()
                .min_w(px(0.0))
                .ml(scale.text_at(LATEST.subline_margin))
                .truncate()
                .text_size(scale.text_at(LATEST.subline_size))
                .text_color(translucent_ink(LATEST.subline_alpha))
                .child(text)
        }));

    let body = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(scale.text_at(LATEST.line_gap))
        .children(line_text(composition, PreviewLineRole::Label).map(|text| {
            div()
                .w_full()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(scale.text_at(LATEST.label_size))
                .text_color(inks.text)
                .child(text)
        }))
        .child(value);

    let mark = composition.mark.map(|mark| {
        let glyph = match mark {
            PreviewMark::Donation => Icon::Coin,
            PreviewMark::NowPlaying => Icon::Music,
        };
        div()
            .flex_none()
            .child(icon(glyph, scale.text_at(LATEST.icon_size), inks.border))
    });

    let card = div()
        .flex_none()
        .w_full()
        .flex()
        .items_center()
        .gap(scale.text_at(LATEST.gap))
        .overflow_hidden()
        .py(scale.text_at(LATEST.padding_block))
        .px(scale.text_at(LATEST.padding_inline))
        .rounded(scale.text_at(LATEST.radius))
        .border(scale.at(LATEST.border))
        .border_color(inks.border)
        .bg(surface(LATEST.surface_alpha))
        .font_family(family)
        .children(mark)
        .child(body);

    sized(card, plan).into_any_element()
}

fn line_text(composition: &PreviewComposition, role: PreviewLineRole) -> Option<SharedString> {
    composition
        .lines
        .iter()
        .find(|line| line.role == role)
        .map(|line| SharedString::from(line.text.clone()))
}

fn tally_separator_range(tally: &str) -> Option<Range<usize>> {
    tally
        .find(TALLY_SEPARATOR)
        .map(|start| start..start + TALLY_SEPARATOR.len())
}

fn tally_text(tally: SharedString) -> StyledText {
    let highlights = tally_separator_range(&tally).map(|range| {
        let ink = Hsla::from(translucent_ink(GOAL.separator_alpha));
        (range, HighlightStyle::from(ink))
    });
    StyledText::new(tally).with_highlights(highlights)
}

fn author_ink(composition: &PreviewComposition) -> Rgba {
    composition
        .author_ink
        .map_or_else(bright_ink, |chosen| page_color(chosen, OPAQUE))
}

fn bright_ink() -> Rgba {
    page_color(BRIGHT_INK_RGB, OPAQUE)
}

fn translucent_ink(alpha: f32) -> Rgba {
    page_color(BRIGHT_INK_RGB, alpha)
}

fn surface(alpha: f32) -> Rgba {
    page_color(SURFACE_RGB, alpha)
}

fn page_color([red, green, blue]: [u8; 3], alpha: f32) -> Rgba {
    Rgba {
        r: f32::from(red) / CHANNEL_MAX,
        g: f32::from(green) / CHANNEL_MAX,
        b: f32::from(blue) / CHANNEL_MAX,
        a: alpha,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS_FACTOR: f32 = 0.5;
    const TEXT_FACTOR: f32 = 2.0;

    const ALERT_KIND: &str = forge_overlay::kinds::alert::KIND_ID;
    const CHAT_KIND: &str = forge_overlay::kinds::chat::KIND_ID;
    const FRAME_KIND: &str = forge_overlay::kinds::frame::KIND_ID;
    const GOAL_KIND: &str = forge_overlay::kinds::goal::KIND_ID;
    const TICKER_KIND: &str = forge_overlay::kinds::ticker::KIND_ID;
    const AUDIO_KIND: &str = "overlay.audio";

    fn element(kind: &str, text_size: Option<u32>) -> PreviewElement {
        let mut registry = forge_overlay::OverlayKindRegistry::new();
        forge_overlay::register_builtin_kinds(&mut registry).unwrap();
        PreviewElement {
            text_size,
            sizing: registry
                .get(kind)
                .and_then(|descriptor| descriptor.sizing()),
        }
    }

    fn scale() -> Scale {
        Scale::new(CANVAS_FACTOR, TEXT_FACTOR)
    }

    fn extents(mut root: Div) -> [Option<Length>; 4] {
        let style = root.style();
        [
            style.size.width,
            style.max_size.width,
            style.size.height,
            style.max_size.height,
        ]
    }

    fn card_bounds() -> PreviewCard {
        PreviewCard {
            min_width: 100,
            min_height: 600,
            max_width: Some(300),
            max_height: None,
            overflow: PreviewTextOverflow::Wrap,
        }
    }

    fn card_extents(mut card: Div) -> [Option<Length>; 4] {
        let style = card.style();
        [
            style.min_size.width,
            style.max_size.width,
            style.min_size.height,
            style.max_size.height,
        ]
    }

    fn room() -> Size<Pixels> {
        Size {
            width: px(1000.0),
            height: px(200.0),
        }
    }

    fn whole() -> Option<Length> {
        Some(Length::from(relative(1.0)))
    }

    mod scale {
        use super::*;

        #[test]
        fn at_ignores_text_factor() {
            assert_eq!(scale().at(10.0), px(5.0));
        }

        #[test]
        fn text_at_applies_text_factor() {
            assert_eq!(scale().text_at(10.0), px(10.0));
        }
    }

    mod element_plan {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::chosen_size_over_base(ALERT_KIND, Some(40), 2.0)]
        #[case::kind_without_sizing(AUDIO_KIND, Some(40), 1.0)]
        #[case::no_text_size(ALERT_KIND, None, 1.0)]
        fn text_scale(#[case] kind: &str, #[case] text_size: Option<u32>, #[case] expected: f32) {
            assert_eq!(
                ElementPlan::of(element(kind, text_size)).text_scale(),
                expected
            );
        }
    }

    mod sized {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::alert(ALERT_KIND, [None, whole(), None, whole()])]
        #[case::chat(CHAT_KIND, [whole(), None, whole(), None])]
        #[case::goal(GOAL_KIND, [whole(), None, None, whole()])]
        #[case::ticker(TICKER_KIND, [whole(), None, None, whole()])]
        #[case::frame(FRAME_KIND, [None, None, None, None])]
        #[case::audio(AUDIO_KIND, [None, None, None, None])]
        fn binds_element_like_its_stylesheet(
            #[case] kind: &str,
            #[case] expected: [Option<Length>; 4],
        ) {
            let plan = ElementPlan::of(element(kind, None));

            assert_eq!(extents(sized(div(), plan)), expected);
        }
    }

    mod tally_separator_range {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::spaced("42 / 100", Some(2..5))]
        #[case::first_of_several("a / b / c", Some(1..4))]
        #[case::single_number("42", None)]
        #[case::unspaced("42/100", None)]
        #[case::empty("", None)]
        fn finds_spaced_separator(
            #[case] tally: &str,
            #[case] expected: Option<std::ops::Range<usize>>,
        ) {
            assert_eq!(tally_separator_range(tally), expected);
        }
    }

    mod author_ink {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::default_white(None, page_color(BRIGHT_INK_RGB, OPAQUE))]
        #[case::chosen_color(Some([0x10, 0x20, 0x30]), page_color([0x10, 0x20, 0x30], OPAQUE))]
        fn follows_chosen_name_color(#[case] chosen: Option<[u8; 3]>, #[case] expected: Rgba) {
            let mut registry = forge_overlay::OverlayKindRegistry::new();
            forge_overlay::register_builtin_kinds(&mut registry).unwrap();
            let descriptor = registry.get(CHAT_KIND).unwrap();
            let mut composition =
                descriptor.preview(&Default::default(), forge_types::NamesLanguage::default());
            composition.author_ink = chosen;

            assert_eq!(author_ink(&composition), expected);
        }
    }

    mod card_extent {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::scaled_minimum(100, None, (px(50.0), None))]
        #[case::scaled_bounds(100, Some(600), (px(50.0), Some(px(300.0))))]
        #[case::minimum_past_room(800, None, (px(400.0), None))]
        #[case::both_past_room(1000, Some(1200), (px(400.0), Some(px(400.0))))]
        #[case::maximum_past_room(0, Some(2000), (px(0.0), Some(px(400.0))))]
        #[case::maximum_below_minimum(300, Some(100), (px(150.0), Some(px(150.0))))]
        fn stays_within_room_above_minimum(
            #[case] least: u32,
            #[case] most: Option<u32>,
            #[case] expected: (Pixels, Option<Pixels>),
        ) {
            let extent = card_extent(least, most, px(400.0), scale());

            assert_eq!((extent.least, extent.most), expected);
        }
    }

    mod bounded_card {
        use rstest::rstest;

        use super::*;

        #[test]
        fn takes_each_axis_from_bounds_within_room() {
            let plan = ElementPlan::of(element(FRAME_KIND, None)).within(room());

            assert_eq!(
                card_extents(bounded_card(div(), Some(card_bounds()), plan, scale())),
                [
                    Some(px(50.0).into()),
                    Some(px(150.0).into()),
                    Some(px(200.0).into()),
                    None,
                ]
            );
        }

        #[rstest]
        #[case::no_card_bounds(None, true)]
        #[case::no_room_yet(Some(card_bounds()), false)]
        fn leaves_card_unbounded(#[case] bounds: Option<PreviewCard>, #[case] placed: bool) {
            let unplaced = ElementPlan::of(element(FRAME_KIND, None));
            let plan = if placed {
                unplaced.within(room())
            } else {
                unplaced
            };

            assert_eq!(
                card_extents(bounded_card(div(), bounds, plan, scale())),
                [None; 4]
            );
        }
    }
}
