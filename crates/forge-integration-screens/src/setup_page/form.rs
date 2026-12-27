use forge_components::{
    ActivePresentation, BORDER_THIN, CTA_HOVER_ALPHA, Density, FONT_LABEL, FONT_META, FONT_ROW,
    FONT_XS, FONT_XXS, ForgePalette, Icon, KeyActivated, Radius, Spacing, TextInput, design_rems,
    icon, radius, scaled, spacing, spinner, with_alpha,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, FontWeight, Pixels, Rems, Rgba, SharedString,
    div, prelude::*, px,
};

const BOX_TEXT_SIZE: Rems = FONT_XS;
const BOX_PAD_V: Pixels = px(7.0);
pub(super) const BOX_PAD_H: Pixels = px(11.0);
const BOX_RADIUS: Rems = design_rems(7.0);

const FIELD_LABEL_SIZE: Rems = FONT_META;
pub(super) const FIELD_BLOCK_GAP: Pixels = px(12.0);

const ROW_GLYPH: Rems = design_rems(14.0);
const ROW_PAD_V: Pixels = px(8.0);
const ROW_LABEL_SIZE: Rems = FONT_ROW;
const ROW_HINT_SIZE: Rems = FONT_META;

const STRIP_MARGIN: Pixels = px(12.0);
const STRIP_GLYPH: Rems = design_rems(13.0);
const STRIP_TITLE_SIZE: Rems = FONT_LABEL;

const BUTTON_ROW_GAP: Pixels = px(8.0);
const BUTTON_PAD_V: Pixels = px(8.0);
const GHOST_PAD_H: Pixels = px(14.0);
const BUTTON_GAP: Pixels = px(5.0);
const BUTTON_GLYPH: Rems = design_rems(13.0);
const BUSY_OPACITY: f32 = 0.6;

pub(super) const COMPACT_STRIP: StripLook = StripLook {
    gap: design_rems(9.0),
    pad_v: design_rems(8.0),
    pad_h: design_rems(11.0),
};
pub(super) const ROOMY_STRIP: StripLook = StripLook {
    gap: design_rems(10.0),
    pad_v: design_rems(10.0),
    pad_h: design_rems(12.0),
};

pub(super) fn setup_input(
    placeholder: impl Into<SharedString>,
    cx: &mut Context<TextInput>,
) -> TextInput {
    TextInput::new(placeholder, cx)
        .plain()
        .mono()
        .with_font_size(BOX_TEXT_SIZE)
}

pub(super) fn field_label(
    label: String,
    trailing: Vec<AnyElement>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(spacing(Spacing::Sm, density))
        .mb(spacing(Spacing::Xs, density))
        .child(
            div()
                .font_family(cx.mono_family())
                .text_size(FIELD_LABEL_SIZE)
                .text_color(palette.text_muted)
                .child(label.to_uppercase()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(spacing(Spacing::Sm, density))
                .children(trailing),
        )
}

pub(super) fn label_note(note: String, palette: &ForgePalette, cx: &App) -> AnyElement {
    div()
        .font_family(cx.body_family())
        .text_size(FIELD_LABEL_SIZE)
        .text_color(palette.text_faint)
        .child(note)
        .into_any_element()
}

pub(super) fn box_frame(palette: &ForgePalette, density: Density) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .py(scaled(BOX_PAD_V, density))
        .px(scaled(BOX_PAD_H, density))
        .rounded(BOX_RADIUS)
        .border(BORDER_THIN)
        .bg(palette.shell)
}

pub(super) const DETAIL_JOINER: &str = " \u{00b7} ";

pub(super) fn input_box(
    focused: bool,
    invalid: bool,
    palette: &ForgePalette,
    density: Density,
) -> gpui::Div {
    let border = if invalid {
        palette.danger
    } else if focused {
        palette.border_active
    } else {
        palette.border_input
    };
    box_frame(palette, density).border_color(border)
}

pub(super) fn mono_box_text(
    text: impl Into<SharedString>,
    palette: &ForgePalette,
    cx: &App,
) -> gpui::Div {
    div()
        .font_family(cx.mono_family())
        .text_size(BOX_TEXT_SIZE)
        .text_color(palette.text_primary)
        .child(text.into())
}

pub(super) struct RowLabels {
    pub(super) glyph: Option<(Icon, Rgba)>,
    pub(super) label: String,
    pub(super) hint: Option<String>,
}

pub(super) fn row_labels(
    labels: RowLabels,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let text = div()
        .flex()
        .flex_col()
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(ROW_LABEL_SIZE)
                .text_color(palette.text_primary)
                .child(labels.label),
        )
        .children(labels.hint.map(|hint| {
            div()
                .font_family(cx.body_family())
                .text_size(ROW_HINT_SIZE)
                .text_color(palette.text_faint)
                .child(hint)
        }));
    div()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Sm, density))
        .children(
            labels
                .glyph
                .map(|(glyph, tint)| icon(glyph, ROW_GLYPH, tint)),
        )
        .child(text)
        .into_any_element()
}

pub(super) fn setting_row(last: bool, palette: &ForgePalette, density: Density) -> gpui::Div {
    let row = div().w_full().py(scaled(ROW_PAD_V, density));
    if last {
        row
    } else {
        row.border_b(BORDER_THIN)
            .border_color(palette.border_regular)
    }
}

pub(super) enum AttemptStatus {
    Busy(String),
    AwaitingOutside {
        title: String,
        prompt: String,
    },
    Success {
        title: String,
        detail: Option<String>,
    },
    Failure {
        title: String,
        detail: String,
    },
}

#[derive(Clone, Copy)]
pub(super) struct StripLook {
    pub(super) gap: Rems,
    pub(super) pad_v: Rems,
    pub(super) pad_h: Rems,
}

struct StripContent {
    accent: Rgba,
    indicator: AnyElement,
    title: String,
    detail: Option<(String, Rgba)>,
}

impl AttemptStatus {
    pub(super) fn strip(
        &self,
        pulse_id: ElementId,
        look: StripLook,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let content = match self {
            AttemptStatus::Busy(label) => StripContent {
                accent: palette.border_regular,
                indicator: spinner(Icon::Loader2, STRIP_GLYPH, palette.text_muted)
                    .into_any_element(),
                title: label.clone(),
                detail: None,
            },
            AttemptStatus::AwaitingOutside { title, prompt } => StripContent {
                accent: palette.warning,
                indicator: forge_components::pulse_dot(pulse_id, palette.warning, PULSE_DOT)
                    .into_any_element(),
                title: title.clone(),
                detail: Some((prompt.clone(), palette.text_faint)),
            },
            AttemptStatus::Success { title, detail } => StripContent {
                accent: palette.success,
                indicator: strip_icon(Icon::Check, palette.success),
                title: title.clone(),
                detail: detail.clone().map(|detail| (detail, palette.text_muted)),
            },
            AttemptStatus::Failure { title, detail } => StripContent {
                accent: palette.danger,
                indicator: strip_icon(Icon::AlertTriangle, palette.danger),
                title: title.clone(),
                detail: Some((detail.clone(), palette.text_muted)),
            },
        };
        outcome_strip(content, look, palette, density, cx)
    }
}

const PULSE_DOT: Rems = design_rems(8.0);
const IDLE_TEXT_SIZE: Rems = FONT_META;

pub(super) fn idle_strip(
    hint: String,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    strip_frame(COMPACT_STRIP, palette, density)
        .border_color(palette.border_regular)
        .child(strip_icon(Icon::Clock, palette.text_faint))
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(IDLE_TEXT_SIZE)
                .text_color(palette.text_muted)
                .child(hint),
        )
        .into_any_element()
}

fn strip_icon(glyph: Icon, tint: Rgba) -> AnyElement {
    icon(glyph, STRIP_GLYPH, tint).into_any_element()
}

fn strip_frame(look: StripLook, palette: &ForgePalette, density: Density) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(look.gap)
        .py(look.pad_v)
        .px(look.pad_h)
        .my(scaled(STRIP_MARGIN, density))
        .rounded(BOX_RADIUS)
        .border(BORDER_THIN)
        .bg(palette.shell)
}

fn outcome_strip(
    content: StripContent,
    look: StripLook,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let mut text = div().flex_1().min_w(px(0.0)).flex().flex_col().child(
        div()
            .font_family(cx.body_family())
            .font_weight(FontWeight::MEDIUM)
            .text_size(STRIP_TITLE_SIZE)
            .text_color(palette.text_primary)
            .child(content.title),
    );
    if let Some((detail, tint)) = content.detail {
        text = text.child(
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .text_color(tint)
                .child(detail),
        );
    }

    strip_frame(look, palette, density)
        .border_color(content.accent)
        .child(content.indicator)
        .child(text)
        .into_any_element()
}

pub(super) struct ActionButton {
    pub(super) id: ElementId,
    pub(super) glyph: Icon,
    pub(super) label: String,
    pub(super) disabled: bool,
}

pub(super) fn test_button<V: 'static>(
    button: ActionButton,
    palette: &ForgePalette,
    on_click: fn(&mut V, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let density = cx.density();
    let disabled = button.disabled;
    div()
        .id(button.id)
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(scaled(BUTTON_GAP, density))
        .py(scaled(BUTTON_PAD_V, density))
        .px(scaled(GHOST_PAD_H, density))
        .rounded(radius(Radius::Sm))
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|s| s.border_color(palette.border_input))
                .key_activated(palette.text_primary)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| on_click(this, cx)))
        })
        .when(disabled, |el| el.opacity(BUSY_OPACITY))
        .child(icon(button.glyph, BUTTON_GLYPH, palette.text_secondary))
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_secondary)
                .child(button.label),
        )
        .into_any_element()
}

pub(super) fn submit_button<V: 'static>(
    button: ActionButton,
    palette: &ForgePalette,
    on_click: fn(&mut V, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let density = cx.density();
    let disabled = button.disabled;
    div()
        .id(button.id)
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(scaled(BUTTON_GAP, density))
        .py(scaled(BUTTON_PAD_V, density))
        .px(spacing(Spacing::Md, density))
        .rounded(radius(Radius::Sm))
        .bg(palette.brand)
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|s| s.bg(with_alpha(palette.brand, CTA_HOVER_ALPHA)))
                .key_activated(palette.text_primary)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| on_click(this, cx)))
        })
        .when(disabled, |el| el.opacity(BUSY_OPACITY))
        .child(icon(button.glyph, BUTTON_GLYPH, palette.shell))
        .child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::MEDIUM)
                .text_size(FONT_XS)
                .text_color(palette.shell)
                .child(button.label),
        )
        .into_any_element()
}

pub(super) fn button_row(buttons: Vec<AnyElement>, density: Density) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(scaled(BUTTON_ROW_GAP, density))
        .children(buttons)
        .into_any_element()
}
