use forge_components::FONT_HERO;
use forge_components::design_rems;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, BORDER_THIN, Density, FONT_XS, ForgePalette, Icon, Radius, Spacing, icon,
    radius, scaled, spacing, toggle, tr,
};
use forge_soundboard::settings::save_enabled;
use gpui::{AnyElement, App, ClickEvent, Context, Rems, div, prelude::*, px};

use super::routing::{ROUTING_PAD, SoundboardRouting};
use super::{LABEL_FS, SoundboardView};

const HEADER_ICON_GAP: gpui::Pixels = px(5.0);

const HERO_ICON_TILE: gpui::Rems = design_rems(40.0);
const HERO_ICON_TILE_RADIUS: gpui::Rems = design_rems(10.0);
const HERO_GLYPH: gpui::Rems = design_rems(20.0);
const HERO_TITLE_FS: Rems = FONT_HERO;
const HERO_GAP: gpui::Pixels = px(14.0);
const HEADER_ICON: gpui::Rems = design_rems(13.0);

impl SoundboardRouting {
    fn toggle_enabled(&mut self, cx: &mut Context<Self>) {
        self.settings = self
            .handles
            .player
            .update_settings(|settings| settings.enabled = !settings.enabled);
        let repo = Arc::clone(&self.settings_repo);
        let value = self.settings.enabled;
        self.settings_writers.write_reporting(
            "enabled",
            async move { save_enabled(repo.as_ref(), value).await },
            tr!("soundboard_persist_failed"),
            cx,
        );
        cx.notify();
    }

    pub(super) fn render_hero(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = self.settings.enabled;
        let label_color = if enabled {
            palette.success
        } else {
            palette.text_faint
        };
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(scaled(HERO_GAP, density))
            .py(scaled(ROUTING_PAD, density))
            .px(spacing(Spacing::Lg, density))
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .bg(palette.elevated)
            .child(
                div()
                    .flex_shrink_0()
                    .size(HERO_ICON_TILE)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(HERO_ICON_TILE_RADIUS)
                    .bg(palette.surface_overlay)
                    .child(icon(Icon::Music, HERO_GLYPH, palette.accent_peach)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(HERO_TITLE_FS)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(tr!("soundboard_hero_title")),
                    )
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_XS)
                            .text_color(palette.text_muted)
                            .child(tr!("soundboard_hero_blurb")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Sm, density))
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(LABEL_FS)
                            .text_color(label_color)
                            .child(if enabled {
                                tr!("soundboard_hero_enabled")
                            } else {
                                tr!("soundboard_hero_disabled")
                            }),
                    )
                    .child(toggle(enabled, palette).on_click(
                        "sb-enabled",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_enabled(cx)),
                    )),
            )
            .into_any_element()
    }
}

impl SoundboardView {
    pub(super) fn render_header_right(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let device = self.routing.read(cx).device_short_label();
        let summary = tr!(
            "soundboard_header_summary",
            device = device.as_str(),
            count = i64::try_from(self.pads.read(cx).clip_count()).unwrap_or(i64::MAX)
        );
        div()
            .flex()
            .items_center()
            .gap(scaled(HEADER_ICON_GAP, density))
            .child(icon(Icon::Volume, HEADER_ICON, palette.success))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(LABEL_FS)
                    .text_color(palette.text_muted)
                    .child(summary),
            )
            .into_any_element()
    }
}
