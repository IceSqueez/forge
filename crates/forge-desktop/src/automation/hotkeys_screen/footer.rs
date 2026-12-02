use forge_components::Density;
use forge_components::FONT_XXS;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use forge_components::{
    ActivePresentation, BORDER_THIN, ForgePalette, fmt_display_relative, scaled, status_dot, tr,
};
use gpui::{AnyElement, App, Pixels, Rems, div, prelude::*, px};

use super::HotkeysScreenView;

const FOOTER_FS: Rems = FONT_XXS;
const FOOTER_DOT: Rems = design_rems(6.0);
const FOOTER_PAD_V: Pixels = px(7.0);
const FOOTER_PAD_H: Pixels = px(14.0);
const FOOTER_MT: Rems = design_rems(14.0);
const FOOTER_SEPARATOR: &str = "·";

impl HotkeysScreenView {
    pub(super) fn render_footer(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let listener = if self.enabled {
            tr!("hotkeys_footer_listening")
        } else {
            tr!("hotkeys_footer_stopped")
        };
        let (dot, right) = if self.conflicts == 0 {
            (palette.success, tr!("hotkeys_footer_no_conflicts"))
        } else {
            (
                palette.warning,
                tr!(
                    "hotkeys_footer_conflicts",
                    count = i64::try_from(self.conflicts).unwrap_or(i64::MAX)
                ),
            )
        };
        let synthesized = self.last_synthesized.map(|at| {
            div()
                .flex()
                .items_center()
                .gap(spacing(Spacing::Xs, density))
                .child(footer_text(FOOTER_SEPARATOR.to_owned(), palette, cx))
                .child(status_dot(palette.warning, FOOTER_DOT))
                .child(
                    div()
                        .font_family(cx.mono_family())
                        .text_size(FOOTER_FS)
                        .text_color(palette.warning)
                        .child(tr!(
                            "hotkeys_footer_hold_closed",
                            when = fmt_display_relative(Some(at))
                        )),
                )
        });

        div()
            .w_full()
            .mt(FOOTER_MT)
            .flex()
            .items_center()
            .justify_between()
            .py(scaled(FOOTER_PAD_V, density))
            .px(scaled(FOOTER_PAD_H, density))
            .border_t(BORDER_THIN)
            .border_color(palette.surface_overlay)
            .bg(palette.shell)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xs, density))
                    .child(footer_text(
                        tr!(
                            "hotkeys_footer_bindings",
                            count = i64::try_from(self.total_count()).unwrap_or(i64::MAX)
                        ),
                        palette,
                        cx,
                    ))
                    .child(footer_text(FOOTER_SEPARATOR.to_owned(), palette, cx))
                    .child(footer_text(listener, palette, cx))
                    .children(synthesized),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xs, density))
                    .child(status_dot(dot, FOOTER_DOT))
                    .child(footer_text(right, palette, cx)),
            )
            .into_any_element()
    }
}

fn footer_text(text: String, palette: &ForgePalette, cx: &App) -> impl IntoElement {
    div()
        .font_family(cx.mono_family())
        .text_size(FOOTER_FS)
        .text_color(palette.text_faint)
        .child(text)
}
