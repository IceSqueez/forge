use forge_components::{
    ActivePresentation, BORDER_THIN, Density, FONT_LABEL, FONT_SECTION_LABEL, ForgePalette,
    Spacing, design_rems, scaled, spacing,
};
use forge_hotkey::combo_keys;
use gpui::{App, IntoElement, ParentElement, Pixels, Rems, SharedString, Styled, div, px};

const SECTION_LABEL_MB: Rems = design_rems(8.0);

const KEYCAP_FS: Rems = FONT_LABEL;
const KEYCAP_RADIUS: Rems = design_rems(5.0);
const KEYCAP_PAD_V: Pixels = px(3.0);
const KEYCAP_PAD_H: Pixels = px(8.0);
const KEYCAP_MIN_W: Rems = design_rems(24.0);

pub(crate) fn keycaps(
    combo: &str,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let mut row = div()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xxs, density));
    for key in combo_keys(combo) {
        row = row.child(
            div()
                .flex_none()
                .min_w(KEYCAP_MIN_W)
                .py(scaled(KEYCAP_PAD_V, density))
                .px(scaled(KEYCAP_PAD_H, density))
                .rounded(KEYCAP_RADIUS)
                .border(BORDER_THIN)
                .border_color(palette.border_regular)
                .bg(palette.shell)
                .text_align(gpui::TextAlign::Center)
                .font_family(cx.mono_family())
                .text_size(KEYCAP_FS)
                .text_color(palette.text_primary)
                .child(key.to_owned()),
        );
    }
    row
}

pub(crate) fn section_caption(label: &str, palette: &ForgePalette, cx: &App) -> impl IntoElement {
    div()
        .w_full()
        .mb(SECTION_LABEL_MB)
        .font_family(cx.mono_family())
        .text_size(FONT_SECTION_LABEL)
        .text_color(palette.text_muted)
        .child(SharedString::from(label.to_uppercase()))
}
