use forge_components::Density;
use forge_components::FONT_FIELD;
use forge_components::FONT_META;
use forge_components::OverflowRevealingFocus;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use forge_components::{
    ActivePresentation, BORDER_THIN, FONT_XS, FONT_XXS, ForgePalette, Icon, KeyActivated,
    empty_state, icon, scaled, segment, segmented, tr,
};
use forge_overlay::look_contract;
use forge_storage::OverlayDefinition;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FontWeight, Pixels, Rems, SharedString, div,
    prelude::*, px,
};

use super::OverlaysView;
use super::bindings_panel::bindings_reference;
use super::editor_state::EditorMode;
use super::property_panel::override_notice;

const HEAD_PAD_V: Pixels = px(9.0);
const HEAD_GLYPH: Rems = design_rems(15.0);
const HEAD_TITLE_FS: Rems = FONT_FIELD;

const URL_BOX_GAP: Pixels = px(8.0);
const URL_BOX_PAD_V: Pixels = px(5.0);
const URL_BOX_RADIUS: Rems = design_rems(7.0);
const URL_FS: Rems = FONT_META;
const URL_GLYPH: Rems = design_rems(12.0);
const COPY_GAP: Pixels = px(3.0);

const NOTICE_PAD_V: Pixels = px(8.0);
const NOTICE_GLYPH: Rems = design_rems(12.0);

const STAGE_PAD: Pixels = px(20.0);

const PROPERTY_PANE_W: Rems = design_rems(246.0);
const PROPERTY_PANE_PAD: Pixels = px(14.0);

fn property_pane_frame(palette: &ForgePalette) -> Div {
    div()
        .flex_none()
        .w(PROPERTY_PANE_W)
        .min_w(PROPERTY_PANE_W)
        .max_w(PROPERTY_PANE_W)
        .h_full()
        .flex()
        .flex_col()
        .bg(palette.shell)
        .border_l(BORDER_THIN)
        .border_color(palette.border_regular)
}

impl OverlaysView {
    pub(super) fn render_editor_pane(
        &self,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let pane = div()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .flex()
            .flex_col()
            .bg(palette.base);

        let Some(definition) = self.selected_definition() else {
            return pane
                .child(self.render_stage(None, palette, cx))
                .into_any_element();
        };

        let unavailable_notice = (!self.visuals(definition, palette).is_available())
            .then(|| self.render_unavailable_notice(definition, palette, density, cx));

        pane.child(self.render_selection_header(definition, palette, cx))
            .children(unavailable_notice)
            .children(self.render_schema_notice(definition, palette, density, cx))
            .child(self.render_stage(Some(definition), palette, cx))
            .into_any_element()
    }

    fn render_selection_header(
        &self,
        definition: &OverlayDefinition,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let visuals = self.visuals(definition, palette);

        div()
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .px(spacing(Spacing::Md, density))
            .py(scaled(HEAD_PAD_V, density))
            .bg(palette.elevated)
            .border_b(BORDER_THIN)
            .border_color(palette.border_regular)
            .child(icon(visuals.icon, HEAD_GLYPH, visuals.accent))
            .child(
                div()
                    .flex_none()
                    .font_family(cx.body_family())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(HEAD_TITLE_FS)
                    .text_color(palette.text_primary)
                    .child(definition.display_name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_faint)
                    .child(definition.id.as_str().to_owned()),
            )
            .child(self.render_mode_switch(visuals.accent, palette, cx))
            .child(div().flex_1().min_w(px(0.0)))
            .child(self.render_url_box(definition, palette, cx))
            .into_any_element()
    }

    fn render_mode_switch(
        &self,
        accent: gpui::Rgba,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let design = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.set_mode(EditorMode::Design, cx);
        });
        let code = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.set_mode(EditorMode::Code, cx);
        });

        div()
            .flex_none()
            .child(
                segmented(
                    vec![
                        segment(
                            "overlays-mode-design",
                            tr!("overlays_mode_design"),
                            self.mode() == EditorMode::Design,
                            design,
                        )
                        .icon(Icon::Adjustments),
                        segment(
                            "overlays-mode-code",
                            tr!("overlays_mode_code"),
                            self.mode() == EditorMode::Code,
                            code,
                        )
                        .icon(Icon::Code),
                    ],
                    palette,
                )
                .subtle(palette)
                .accent(accent),
            )
            .into_any_element()
    }

    pub(super) fn render_property_pane(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> Option<AnyElement> {
        let definition = self.selected_definition()?;

        let body = match (self.mode(), self.panel_view()) {
            (EditorMode::Design, Some(panel)) => return Some(panel.into_any_element()),
            (EditorMode::Design, None) => property_pane_frame(palette)
                .items_center()
                .justify_center()
                .p(scaled(PROPERTY_PANE_PAD, density))
                .child(
                    empty_state(tr!("overlays_panel_unavailable"), palette)
                        .glyph(Icon::AlertTriangle),
                ),
            (EditorMode::Code, _) => {
                let look = self
                    .handles
                    .kinds
                    .get(&definition.kind_id)
                    .map(look_contract);
                property_pane_frame(palette).child(
                    div()
                        .id(SharedString::from(format!(
                            "overlays-bindings-{}",
                            definition.id.as_str()
                        )))
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_revealing_focus()
                        .p(scaled(PROPERTY_PANE_PAD, density))
                        .flex()
                        .flex_col()
                        .children(override_notice(
                            &definition.source_overrides,
                            palette,
                            density,
                            cx,
                        ))
                        .children(bindings_reference(look.as_ref(), palette, density, cx)),
                )
            }
        };

        Some(body.into_any_element())
    }

    fn render_url_box(
        &self,
        definition: &OverlayDefinition,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let box_frame = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(scaled(URL_BOX_GAP, density))
            .px(spacing(Spacing::Sm, density))
            .py(scaled(URL_BOX_PAD_V, density))
            .rounded(URL_BOX_RADIUS)
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .bg(palette.shell)
            .font_family(cx.mono_family())
            .text_size(URL_FS);

        let Some(url) = self.displayed_overlay_url(&definition.id) else {
            return box_frame
                .child(icon(Icon::Link, URL_GLYPH, palette.text_faint))
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_color(palette.text_faint)
                        .child(tr!("overlays_url_not_served")),
                )
                .into_any_element();
        };

        let id = definition.id.clone();
        box_frame
            .child(icon(Icon::Link, URL_GLYPH, palette.text_faint))
            .child(div().text_color(palette.text_secondary).child(url))
            .child(
                div()
                    .id("overlays-copy-url")
                    .flex()
                    .items_center()
                    .gap(scaled(COPY_GAP, density))
                    .cursor_pointer()
                    .text_color(palette.brand)
                    .key_activated(palette.text_primary)
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.copy_url(&id, cx)),
                    )
                    .child(icon(Icon::Copy, URL_GLYPH, palette.brand))
                    .child(tr!("overlays_url_copy")),
            )
            .into_any_element()
    }

    fn render_unavailable_notice(
        &self,
        definition: &OverlayDefinition,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        div()
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .px(spacing(Spacing::Md, density))
            .py(scaled(NOTICE_PAD_V, density))
            .bg(palette.shell)
            .border_b(BORDER_THIN)
            .border_color(palette.border_regular)
            .child(icon(Icon::AlertTriangle, NOTICE_GLYPH, palette.warning))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_muted)
                    .child(tr!(
                        "overlays_type_unavailable_notice",
                        kind = definition.kind_id.as_str()
                    )),
            )
            .into_any_element()
    }

    fn render_stage(
        &self,
        selection: Option<&OverlayDefinition>,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let (message, glyph) = match selection {
            Some(definition) if self.mode() == EditorMode::Design => {
                return self.render_design_stage(definition, palette, cx);
            }
            Some(definition) => return self.render_code_stage(definition, palette, cx),
            None if !self.registry.list_load.is_loaded() => {
                return div().flex_1().into_any_element();
            }
            None if self.registry.overlays.is_empty() => {
                (tr!("overlays_stage_empty"), Icon::Browser)
            }
            None => (tr!("overlays_stage_select"), Icon::Browser),
        };

        div()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .p(scaled(STAGE_PAD, density))
            .flex()
            .items_center()
            .justify_center()
            .child(empty_state(message, palette).glyph(glyph))
            .into_any_element()
    }
}
