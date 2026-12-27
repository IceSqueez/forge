use forge_components::{
    ActivePresentation, BORDER_THIN, BreadcrumbCrumb, Density, FONT_FIELD, FONT_LABEL, FONT_MD,
    FONT_META, FONT_XS, ForgePalette, Icon, OverflowRevealingFocus, Radius, Spacing, design_rems,
    grow_cell, icon, page_frame, radius, scaled, spacing, status_dot, tr,
};
use forge_platform_core::{SetupFragment, SetupFragmentTone, SetupGuide};
use forge_ui_base::user_text_string;
use gpui::{
    AnyElement, App, ElementId, FontWeight, Pixels, Rems, Rgba, SharedString, div, prelude::*, px,
};

const BODY_PAD_V: Pixels = px(18.0);
const BODY_PAD_H: Pixels = px(22.0);
const SECTION_GAP: Pixels = px(14.0);
const COLUMN_GAP: Pixels = px(12.0);

const HERO_PAD_H: Pixels = px(18.0);
const HERO_TEXT_GAP: Pixels = px(2.0);
const HERO_TILE: Rems = design_rems(48.0);
const HERO_TILE_RADIUS: Rems = design_rems(11.0);
const HERO_GLYPH: Rems = design_rems(24.0);

const CARD_HEAD_PAD_V: Pixels = px(12.0);
const CARD_HEAD_PAD_H: Pixels = px(14.0);
const CARD_BODY_PAD: Pixels = px(14.0);
const CARD_TITLE_SIZE: Rems = FONT_FIELD;
const CARD_TITLE_GAP: Pixels = px(7.0);
const CARD_GLYPH: Rems = design_rems(14.0);

const STEP_PAD_V: Pixels = px(7.0);
const STEP_NUMBER_SIZE: Rems = FONT_META;
const STEP_TEXT_SIZE: Rems = FONT_LABEL;
const STEP_LINE_HEIGHT: Rems = design_rems(17.25);
const INTRO_LINE_HEIGHT: Rems = design_rems(17.8);

const HEADER_STATUS_GAP: Pixels = px(5.0);
const HEADER_DOT_SIZE: Rems = design_rems(7.0);
const HEADER_STATUS_SIZE: Rems = FONT_LABEL;

const LEFT_COLUMN_GROW: f32 = 10.0;
const RIGHT_COLUMN_GROW: f32 = 12.0;

pub(super) enum HeroMark {
    Glyph(Icon),
    Letter(&'static str),
}

pub(super) struct Hero {
    pub(super) mark: HeroMark,
    pub(super) tint: Rgba,
    pub(super) title: String,
    pub(super) subtitle: String,
}

pub(super) struct SetupChrome {
    pub(super) scroll_id: ElementId,
    pub(super) crumbs: Vec<BreadcrumbCrumb>,
    pub(super) shows_not_connected: bool,
    pub(super) hero: Hero,
    pub(super) guide: Option<(SetupGuide, Rgba)>,
    pub(super) form: AnyElement,
}

impl SetupChrome {
    pub(super) fn render(self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        let settings = settings_card(self.form, palette, density, cx);
        let columns = div()
            .w_full()
            .flex()
            .items_stretch()
            .gap(scaled(COLUMN_GAP, density))
            .mb(scaled(SECTION_GAP, density));
        let columns = match self.guide {
            Some((guide, number_tint)) => columns
                .child(grow_cell(
                    guide_card(&guide, number_tint, palette, density, cx),
                    LEFT_COLUMN_GROW,
                ))
                .child(grow_cell(settings, RIGHT_COLUMN_GROW)),
            None => columns.child(grow_cell(settings, RIGHT_COLUMN_GROW)),
        };

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .mb(scaled(SECTION_GAP, density))
                    .child(hero(self.hero, palette, density, cx)),
            )
            .child(columns);

        let scroll = div()
            .id(self.scroll_id)
            .flex_1()
            .overflow_y_revealing_focus()
            .bg(palette.base)
            .child(
                div()
                    .w_full()
                    .py(scaled(BODY_PAD_V, density))
                    .px(scaled(BODY_PAD_H, density))
                    .child(body),
            );

        let frame = page_frame(self.crumbs, palette).density(density);
        let frame = if self.shows_not_connected {
            frame.header_right(header_status(palette, density, cx))
        } else {
            frame
        };
        frame.body(scroll).into_any_element()
    }
}

fn hero(hero: Hero, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
    let mark = match hero.mark {
        HeroMark::Glyph(glyph) => icon(glyph, HERO_GLYPH, hero.tint).into_any_element(),
        HeroMark::Letter(letter) => div()
            .font_family(cx.body_family())
            .font_weight(FontWeight::MEDIUM)
            .text_size(HERO_GLYPH)
            .text_color(hero.tint)
            .child(letter)
            .into_any_element(),
    };
    let tile = div()
        .flex_none()
        .size(HERO_TILE)
        .flex()
        .items_center()
        .justify_center()
        .rounded(HERO_TILE_RADIUS)
        .bg(palette.surface_overlay)
        .child(mark);

    let text = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(scaled(HERO_TEXT_GAP, density))
        .child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::MEDIUM)
                .text_size(FONT_MD)
                .text_color(palette.text_primary)
                .child(hero.title),
        )
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_muted)
                .child(hero.subtitle),
        );

    card_shell(palette)
        .flex()
        .items_center()
        .gap(spacing(Spacing::Md, density))
        .py(spacing(Spacing::Md, density))
        .px(scaled(HERO_PAD_H, density))
        .child(tile)
        .child(text)
        .into_any_element()
}

fn guide_card(
    guide: &SetupGuide,
    number_tint: Rgba,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let count = guide.steps.len();
    let rows = guide.steps.iter().enumerate().map(|(index, step)| {
        let number = index + 1;
        step_row(
            SharedString::from(format!("{number}.")),
            step.fragments
                .iter()
                .flat_map(|fragment| fragment_words(fragment, palette, cx))
                .collect(),
            number == count,
            number_tint,
            palette,
            density,
            cx,
        )
    });

    let intro = div()
        .font_family(cx.body_family())
        .text_size(STEP_TEXT_SIZE)
        .text_color(palette.text_muted)
        .line_height(INTRO_LINE_HEIGHT)
        .mb(scaled(SECTION_GAP, density))
        .child(user_text_string(&guide.intro));

    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .p(scaled(CARD_BODY_PAD, density))
        .child(intro)
        .children(rows);

    card_shell(palette)
        .flex()
        .flex_col()
        .child(card_header(
            Icon::InfoCircle,
            palette.info,
            tr!("integration_setup_guide_title"),
            palette,
            density,
            cx,
        ))
        .child(body)
        .into_any_element()
}

fn settings_card(
    form: AnyElement,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .p(scaled(CARD_BODY_PAD, density))
        .child(form);

    card_shell(palette)
        .flex()
        .flex_col()
        .child(card_header(
            Icon::Plug,
            palette.success,
            tr!("integration_setup_settings_title"),
            palette,
            density,
            cx,
        ))
        .child(body)
        .into_any_element()
}

fn header_status(palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(scaled(HEADER_STATUS_GAP, density))
        .child(status_dot(palette.text_faint, HEADER_DOT_SIZE))
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(HEADER_STATUS_SIZE)
                .text_color(palette.text_muted)
                .child(tr!("common_status_not_connected")),
        )
        .into_any_element()
}

pub(super) fn card_shell(palette: &ForgePalette) -> gpui::Div {
    div()
        .w_full()
        .rounded(radius(Radius::Md))
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .bg(palette.elevated)
}

fn card_header(
    glyph: Icon,
    tint: Rgba,
    title: String,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(scaled(CARD_TITLE_GAP, density))
        .py(scaled(CARD_HEAD_PAD_V, density))
        .px(scaled(CARD_HEAD_PAD_H, density))
        .border_b(BORDER_THIN)
        .border_color(palette.border_regular)
        .child(icon(glyph, CARD_GLYPH, tint))
        .child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::MEDIUM)
                .text_size(CARD_TITLE_SIZE)
                .text_color(palette.text_primary)
                .child(title),
        )
}

fn fragment_words(fragment: &SetupFragment, palette: &ForgePalette, cx: &App) -> Vec<AnyElement> {
    let (tint, family) = match fragment.tone {
        SetupFragmentTone::Plain => (palette.text_primary, cx.body_family()),
        SetupFragmentTone::Path => (palette.text_muted, cx.body_family()),
        SetupFragmentTone::Control => (palette.success, cx.body_family()),
        SetupFragmentTone::Code | SetupFragmentTone::DefaultValue => {
            (palette.text_primary, cx.mono_family())
        }
    };
    user_text_string(&fragment.text)
        .split_whitespace()
        .map(|word| {
            div()
                .font_family(family.clone())
                .text_size(STEP_TEXT_SIZE)
                .text_color(tint)
                .line_height(STEP_LINE_HEIGHT)
                .child(word.to_owned())
                .into_any_element()
        })
        .collect()
}

fn step_row(
    number: SharedString,
    words: Vec<AnyElement>,
    last: bool,
    number_tint: Rgba,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let text = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_x(spacing(Spacing::Xxs, density))
        .children(words);

    let mut row = div()
        .w_full()
        .flex()
        .items_start()
        .gap(spacing(Spacing::Sm, density))
        .py(scaled(STEP_PAD_V, density))
        .child(
            div()
                .flex_none()
                .font_family(cx.mono_family())
                .font_weight(FontWeight::MEDIUM)
                .text_size(STEP_NUMBER_SIZE)
                .text_color(number_tint)
                .line_height(STEP_LINE_HEIGHT)
                .child(number),
        )
        .child(text);
    if !last {
        row = row
            .border_b(BORDER_THIN)
            .border_color(palette.border_regular);
    }
    row.into_any_element()
}
