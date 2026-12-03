use super::{ScriptDocument, ScriptDocumentEvent};
use forge_components::design_rems;
use forge_components::{
    ActivePresentation, BORDER_THIN, Density, FONT_SECTION_LABEL, FONT_XS, FONT_XXS, ForgePalette,
    HOVER_FILL_ALPHA, Icon, KeyActivated, Radius, Spacing, fmt_display_relative, icon, radius,
    scaled, spacing, status_dot, tr, with_alpha,
};
use gpui::Rems;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, FontWeight, Pixels, Rgba, SharedString, Window, div, px,
};

const GLYPH_FILE: Rems = design_rems(12.0);
const GLYPH_TOOLBAR: Rems = design_rems(13.0);
const GLYPH_RUN: Rems = design_rems(11.0);
const GLYPH_LINK_CHIP: Rems = design_rems(10.0);
const TOOLBAR_GLYPH_GAP: Pixels = px(5.0);
const LINK_CHIP_PAD_Y: Pixels = px(1.0);
const LINK_CHIP_RADIUS: Rems = design_rems(8.0);
const FILE_BAR_STATUS_DOT: Rems = design_rems(6.0);
const FILE_BAR_DIRTY_DOT: Rems = design_rems(5.0);
const DIVIDER_H: Rems = design_rems(16.0);

impl ScriptDocument {
    pub(super) fn file_bar(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.open.as_ref()?;
        let name = open.record.name.clone();
        let edited = format!(
            "{} {}",
            tr!("script_editor_edited_prefix"),
            fmt_display_relative(Some(open.record.last_modified))
        );

        let (status_color, status_text): (Rgba, String) = if self.compile_error.is_some() {
            (palette.warning, tr!("script_editor_type_check_failed"))
        } else {
            (palette.success, tr!("script_editor_type_check_passed"))
        };

        let mut name_row = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(
                div()
                    .font_family(cx.mono_family())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(name),
            );
        if let Some(linked) = self.linked.as_ref() {
            name_row = name_row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xxs, density))
                    .py(scaled(LINK_CHIP_PAD_Y, density))
                    .px(spacing(Spacing::Xs, density))
                    .rounded(LINK_CHIP_RADIUS)
                    .bg(palette.surface_overlay)
                    .child(icon(Icon::ExternalLink, GLYPH_LINK_CHIP, palette.brand))
                    .child(
                        div()
                            .font_family(cx.mono_family())
                            .text_size(FONT_SECTION_LABEL)
                            .text_color(palette.brand)
                            .child(linked.name.clone()),
                    ),
            );
        }
        if self.current_dirty(cx) {
            name_row = name_row.child(status_dot(palette.warning, FILE_BAR_DIRTY_DOT));
        }

        let status = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .child(status_dot(status_color, FILE_BAR_STATUS_DOT))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XXS)
                    .text_color(status_color)
                    .child(status_text),
            );

        Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(spacing(Spacing::Sm, density))
                .py(spacing(Spacing::Xs, density))
                .px(spacing(Spacing::Md, density))
                .bg(palette.base)
                .border_b(BORDER_THIN)
                .border_color(palette.surface_overlay)
                .child(icon(Icon::FileCode, GLYPH_FILE, palette.brand))
                .child(name_row)
                .child(status)
                .child(div().flex_1())
                .child(
                    div()
                        .font_family(cx.mono_family())
                        .text_size(FONT_XXS)
                        .text_color(palette.text_faint)
                        .child(edited),
                )
                .into_any_element(),
        )
    }

    pub(super) fn toolbar(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let run = self.run_button(palette, density, cx);

        let save = self.toolbar_button(
            "script-save",
            Icon::Download,
            tr!("script_editor_save"),
            density,
            cx.listener(|this, _: &ClickEvent, _, cx| this.save(cx)),
            cx,
        );
        let format = self.toolbar_button(
            "script-format",
            Icon::Refresh,
            tr!("script_editor_format"),
            density,
            cx.listener(|this, _: &ClickEvent, _, cx| this.format(cx)),
            cx,
        );
        let debug = self.disabled_toolbar_button(
            Icon::Bolt,
            tr!("script_editor_debug"),
            palette,
            density,
            cx,
        );
        let api = self.toolbar_button(
            "script-api-docs",
            Icon::Notebook,
            tr!("script_editor_api_docs"),
            density,
            cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_api_docs(cx)),
            cx,
        );

        let open_action = self.open_action_link(palette, density, cx);

        let divider = div()
            .w(BORDER_THIN)
            .h(DIVIDER_H)
            .mx(spacing(Spacing::Xs, density))
            .bg(palette.surface_overlay);

        let left = div()
            .flex()
            .flex_wrap()
            .items_center()
            .child(run)
            .child(save)
            .child(debug)
            .child(format)
            .child(divider)
            .child(api)
            .children(open_action);

        let right = self.sandbox_status(palette, density, cx);

        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_y(spacing(Spacing::Xs, density))
            .py(spacing(Spacing::Xs, density))
            .px(spacing(Spacing::Md, density))
            .bg(palette.elevated)
            .border_b(BORDER_THIN)
            .border_color(palette.surface_overlay)
            .child(div().flex_grow_1().min_w_0().child(left))
            .child(div().flex_none().ml_auto().child(right))
            .into_any_element()
    }

    fn sandbox_status(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let sandbox = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_faint)
                    .child(tr!("script_editor_sandbox_label")),
            )
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.success)
                    .child(tr!("script_editor_sandbox_enabled")),
            );
        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Md, density))
            .child(sandbox)
            .children(self.engine_timeout_ms.map(|ms| {
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_faint)
                    .child(tr!(
                        "script_editor_timeout_ms",
                        ms = i64::try_from(ms).unwrap_or(i64::MAX)
                    ))
            }))
    }

    fn open_action_link(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        self.open.as_ref().and(self.linked.as_ref()).map(|linked| {
            let action_id = linked.id;
            let hover = palette.elevated;
            div()
                .id("script-open-action")
                .flex()
                .items_center()
                .gap(scaled(TOOLBAR_GLYPH_GAP, density))
                .py(spacing(Spacing::Xxs, density))
                .px(spacing(Spacing::Xs, density))
                .rounded(radius(Radius::Sm))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .key_activated(palette.text_primary)
                .on_click(cx.listener(move |_this, _: &ClickEvent, _, cx| {
                    cx.emit(ScriptDocumentEvent::OpenAction(action_id));
                }))
                .child(icon(Icon::ExternalLink, GLYPH_TOOLBAR, palette.brand))
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(FONT_XS)
                        .text_color(palette.brand)
                        .child(tr!("script_editor_open_action")),
                )
        })
    }

    fn run_button(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let run_idle = !self.run_in_flight;
        div()
            .id("script-run")
            .flex()
            .items_center()
            .gap(scaled(TOOLBAR_GLYPH_GAP, density))
            .py(spacing(Spacing::Xxs, density))
            .px(spacing(Spacing::Sm, density))
            .rounded(radius(Radius::Sm))
            .bg(palette.success)
            .when(run_idle, |el| {
                el.cursor_pointer()
                    .hover(|s| s.bg(with_alpha(palette.success, HOVER_FILL_ALPHA)))
                    .key_activated(palette.text_primary)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.run(cx)))
            })
            .when(!run_idle, |el| {
                el.opacity(forge_components::DISABLED_OPACITY)
            })
            .child(icon(Icon::PlayerPlay, GLYPH_RUN, palette.shell))
            .child(
                div()
                    .font_family(cx.body_family())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(FONT_XS)
                    .text_color(palette.shell)
                    .child(tr!("script_editor_run")),
            )
    }

    fn toolbar_button(
        &self,
        id: &'static str,
        glyph: Icon,
        label: impl Into<SharedString>,
        density: Density,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let palette = &cx.palette();
        let hover = palette.elevated;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(scaled(TOOLBAR_GLYPH_GAP, density))
            .py(spacing(Spacing::Xxs, density))
            .px(spacing(Spacing::Xs, density))
            .rounded(radius(Radius::Sm))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .key_activated(palette.text_primary)
            .on_click(handler)
            .child(icon(glyph, GLYPH_TOOLBAR, palette.text_secondary))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_secondary)
                    .child(label.into()),
            )
            .into_any_element()
    }

    fn disabled_toolbar_button(
        &self,
        glyph: Icon,
        label: impl Into<SharedString>,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(scaled(TOOLBAR_GLYPH_GAP, density))
            .py(spacing(Spacing::Xxs, density))
            .px(spacing(Spacing::Xs, density))
            .rounded(radius(Radius::Sm))
            .child(icon(glyph, GLYPH_TOOLBAR, palette.text_faint))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_faint)
                    .child(label.into()),
            )
            .into_any_element()
    }
}
