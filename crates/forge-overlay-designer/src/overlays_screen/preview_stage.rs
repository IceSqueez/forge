use forge_components::Density;
use forge_components::FONT_BADGE;
use forge_components::FONT_XXS;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use forge_components::{
    ActivePresentation, BORDER_THIN, ForgePalette, GlyphArt, Icon, empty_state,
    ghost_button_with_icon, icon, scaled, section_label, segment, segmented, tooltip_builder, tr,
};
use forge_overlay::{
    ContentMargins, OverlayConfig, PreviewCanvas, PreviewComposition, PreviewPosition, ShowTiming,
    effective_overlay_config, preview_page_url, show_timing,
};
use forge_overlay_delivery::{OverlayDelivery, TestFire};
use forge_storage::{OverlayDefinition, OverlayId};
use forge_types::NamesLanguage;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Pixels, Rems, Rgba, Size, Window, canvas, div,
    fill, point, prelude::*, px, size,
};

use crate::overlays_screen::delivery_failure::delivery_failure;
use forge_ui_base::ErrorSink;
use forge_ui_base::RepoFailure;

use super::OverlaysView;
use super::event_wiring::{self, LinkedActions};
use super::preview_shapes::{
    ElementPlan, Scale, StageGlyphs, centers_horizontally, fills_canvas, render_composition,
};

const REGION_PAD: Pixels = px(20.0);

const STAGE_MIN_H: Rems = design_rems(300.0);
const STAGE_RADIUS: Rems = design_rems(10.0);
const CANVAS_NOTE_TOP: Rems = design_rems(8.0);
const CANVAS_NOTE_LEFT: Rems = design_rems(10.0);
const CANVAS_NOTE_FS: Rems = FONT_BADGE;
const CANVAS_NOTE_OPACITY: f32 = 0.6;
const CHECKER_CELL: Pixels = px(11.0);

const HINT_TOP: Rems = design_rems(8.0);
pub(super) const HINT_GAP: Rems = design_rems(6.0);
pub(super) const HINT_FS: Rems = FONT_XXS;
pub(super) const HINT_GLYPH: Rems = design_rems(12.0);

const ZOOM_FACTOR: f32 = 1.0;
const PERCENT: f32 = 100.0;

const UNTIMED_DECAY: Duration = Duration::from_secs(5);

enum TestFirePhase {
    Sending,
    Landed {
        content: OverlayConfig,
        delivery: OverlayDelivery,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeliveryHint {
    Sending,
    Delivered { sources: usize },
    OnlyPreview { tabs: usize },
    NoBrowserSource,
    Undelivered,
}

fn delivery_hint(phase: &TestFirePhase, server_running: bool) -> DeliveryHint {
    match phase {
        TestFirePhase::Sending => DeliveryHint::Sending,
        TestFirePhase::Landed { delivery, .. } => match *delivery {
            OverlayDelivery::Delivered { sources } => DeliveryHint::Delivered { sources },
            OverlayDelivery::OnlyPreview { tabs } => DeliveryHint::OnlyPreview { tabs },
            OverlayDelivery::NoPage if server_running => DeliveryHint::NoBrowserSource,
            OverlayDelivery::NoPage => DeliveryHint::Undelivered,
        },
    }
}

struct TestFireRun {
    overlay: OverlayId,
    phase: TestFirePhase,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum PreviewScale {
    #[default]
    Zoom,
    True,
}

struct StagePreview {
    overlay: OverlayId,
    composition: PreviewComposition,
    plan: ElementPlan,
    icon: Option<GlyphArt>,
    image: Option<Arc<Path>>,
}

#[derive(Default)]
pub(super) struct StageState {
    scale: PreviewScale,
    area: Option<Size<Pixels>>,
    preview: Option<StagePreview>,
    fire: Option<TestFireRun>,
    fire_epoch: u64,
}

impl StageState {
    fn preview_for(&self, id: &OverlayId) -> Option<&StagePreview> {
        self.preview
            .as_ref()
            .filter(|preview| &preview.overlay == id)
    }
}

#[derive(Clone, Copy)]
struct CanvasFit {
    width: Pixels,
    height: Pixels,
    scale: f32,
}

fn fit_canvas(area: Size<Pixels>, canvas: PreviewCanvas) -> Option<CanvasFit> {
    let available_width = f32::from(area.width);
    let available_height = f32::from(area.height);
    if available_width <= 0.0 || available_height <= 0.0 {
        return None;
    }

    let canvas_width = canvas.width as f32;
    let canvas_height = canvas.height as f32;
    if canvas_width <= 0.0 || canvas_height <= 0.0 {
        return None;
    }

    let scale = (available_width / canvas_width).min(available_height / canvas_height);
    Some(CanvasFit {
        width: px(canvas_width * scale),
        height: px(canvas_height * scale),
        scale,
    })
}

impl OverlaysView {
    pub(super) fn clear_test(&mut self, cx: &App) {
        self.stage.fire_epoch = self.stage.fire_epoch.wrapping_add(1);
        self.stage.fire = None;
        self.sync_preview(cx);
    }

    pub(super) fn sync_preview(&mut self, cx: &App) {
        let language = self.handles.date_names.language();
        let next = self.selected_definition().and_then(|definition| {
            let composition = self.preview_composition(definition, language)?;
            let plan = ElementPlan::of(composition.element);
            let image = composition
                .picture_key()
                .and_then(|key| self.preview_image(definition, key, cx));
            Some(StagePreview {
                overlay: definition.id.clone(),
                composition,
                plan,
                icon: self.preview_icon(definition, cx),
                image,
            })
        });
        self.stage.preview = next;
    }

    fn panel_sample(&self, definition: &OverlayDefinition, cx: &App) -> Option<OverlayConfig> {
        let open_panel = self
            .panel_view()
            .filter(|panel| panel.read(cx).overlay_id() == &definition.id);
        match open_panel {
            Some(panel) => Some(panel.read(cx).edited_config(cx)),
            None => self.effective_config(definition),
        }
    }

    fn send_test(&mut self, cx: &mut Context<Self>) {
        if self.is_sending() {
            return;
        }
        let Some(definition) = self.selected_definition() else {
            return;
        };
        let id = definition.id.clone();
        let Some(sample) = self.panel_sample(definition, cx) else {
            return;
        };

        self.stage.fire_epoch = self.stage.fire_epoch.wrapping_add(1);
        let epoch = self.stage.fire_epoch;
        self.stage.fire = Some(TestFireRun {
            overlay: id.clone(),
            phase: TestFirePhase::Sending,
        });

        let service = self.handles.service.clone();
        let samples = self.handles.samples.clone();
        let target = id.clone();
        forge_ui_base::run_async(
            &self.handles.rt_handle,
            async move {
                service
                    .test_fire_sample(&target, &sample, samples.as_ref())
                    .await
                    .map_err(delivery_failure)
            },
            move |this, result: Result<TestFire, RepoFailure>, cx| {
                this.on_test_fired(epoch, result, cx)
            },
            cx,
        );
        cx.notify();
    }

    fn on_test_fired(
        &mut self,
        epoch: u64,
        result: Result<TestFire, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        if self.stage.fire_epoch != epoch {
            return;
        }
        let Some(run) = self.stage.fire.take() else {
            return;
        };

        match result {
            Ok(fired) => {
                let overlay = run.overlay;
                self.start_decay(self.decay_delay(&overlay), epoch, cx);
                self.stage.fire = Some(TestFireRun {
                    overlay,
                    phase: TestFirePhase::Landed {
                        content: fired.content,
                        delivery: fired.delivery,
                    },
                });
                self.sync_preview(cx);
            }
            Err(message) => self.report(message.into(), cx),
        }
        cx.notify();
    }

    fn start_decay(&self, delay: Duration, epoch: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| this.settle_test(epoch, cx));
        })
        .detach();
    }

    fn settle_test(&mut self, epoch: u64, cx: &mut Context<Self>) {
        if self.stage.fire_epoch != epoch {
            return;
        }
        self.stage.fire = None;
        self.sync_preview(cx);
        cx.notify();
    }

    fn is_sending(&self) -> bool {
        matches!(
            self.stage.fire.as_ref().map(|run| &run.phase),
            Some(TestFirePhase::Sending)
        )
    }

    fn decay_delay(&self, id: &OverlayId) -> Duration {
        self.registry
            .overlays
            .iter()
            .find(|item| &item.id == id)
            .and_then(|definition| {
                let descriptor = self.handles.kinds.get(&definition.kind_id)?;
                show_timing(descriptor, &definition.config, None)
            })
            .map_or(UNTIMED_DECAY, ShowTiming::total)
    }

    pub(super) fn effective_config(&self, definition: &OverlayDefinition) -> Option<OverlayConfig> {
        let descriptor = self.handles.kinds.get(&definition.kind_id)?;
        Some(effective_overlay_config(descriptor, &definition.config))
    }

    fn preview_composition(
        &self,
        definition: &OverlayDefinition,
        language: NamesLanguage,
    ) -> Option<PreviewComposition> {
        let descriptor = self.handles.kinds.get(&definition.kind_id)?;
        let mut config = effective_overlay_config(descriptor, &definition.config);
        if let Some(content) = self.landed_content(&definition.id) {
            config.extend(content.iter().map(|(key, v)| (key.clone(), v.clone())));
        }
        Some(descriptor.preview(&config, language))
    }

    fn landed_content(&self, id: &OverlayId) -> Option<&OverlayConfig> {
        let run = self.stage.fire.as_ref().filter(|run| &run.overlay == id)?;
        match &run.phase {
            TestFirePhase::Landed { content, .. } => Some(content),
            TestFirePhase::Sending => None,
        }
    }

    fn set_scale(&mut self, scale: PreviewScale, cx: &mut Context<Self>) {
        if self.stage.scale == scale {
            return;
        }
        self.stage.scale = scale;
        cx.notify();
    }

    fn set_stage_area(&mut self, area: Size<Pixels>, cx: &mut Context<Self>) {
        if self.stage.area == Some(area) {
            return;
        }
        self.stage.area = Some(area);
        cx.notify();
    }

    fn preview_address(&self) -> Option<String> {
        let id = self.registry.selected.as_ref()?;
        Some(preview_page_url(&self.overlay_url(id)?))
    }

    pub(super) fn open_preview_page(&mut self, cx: &mut Context<Self>) {
        let Some(address) = self.preview_address() else {
            return;
        };
        forge_ui_base::open_external(
            &self.handles.rt_handle,
            address,
            ErrorSink::Toast,
            tr!("overlays_preview_open_failed"),
            cx,
        );
    }

    pub(super) fn render_design_stage(
        &self,
        definition: &OverlayDefinition,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let region = div()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .p(scaled(REGION_PAD, density))
            .flex()
            .flex_col();

        let Some(preview) = self.stage.preview_for(&definition.id) else {
            return region
                .items_center()
                .justify_center()
                .child(
                    empty_state(tr!("overlays_preview_unavailable"), palette)
                        .glyph(Icon::AlertTriangle),
                )
                .into_any_element();
        };

        let visuals = self.visuals(definition, palette);
        let served = self.preview_address().is_some();

        region
            .child(self.render_stage_head(
                preview.composition.canvas,
                definition,
                served,
                palette,
                cx,
            ))
            .child(self.render_arena(
                &preview.composition,
                preview.plan,
                StageGlyphs {
                    badge: visuals.icon,
                    icon: preview.icon.clone(),
                    image: preview.image.clone(),
                },
                cx,
            ))
            .children(self.render_motion_timing(definition, served, palette, cx))
            .child(self.render_obs_card(definition, preview.composition.canvas, palette, cx))
            .child(self.render_hints(definition, served, palette, cx))
            .children(event_wiring::render_readout(
                &self.wiring.view,
                &self.wiring.runs,
                palette,
                cx,
            ))
            .into_any_element()
    }

    fn render_stage_head(
        &self,
        canvas: PreviewCanvas,
        definition: &OverlayDefinition,
        served: bool,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let descriptor = self.handles.kinds.get(&definition.kind_id);
        let page = descriptor.is_some_and(|d| d.has_visual_page());
        let test_fire_ok = descriptor.is_some();
        let wireable = self.wiring.view.read(cx).accepts(&definition.kind_id);
        let wire_button = wireable.then(|| {
            event_wiring::entry_button(&self.wiring.view, "overlays-wire-entry-head", palette)
        });
        let run_button = wireable.then(|| self.render_run_linked(palette, cx));

        let size_label = page.then(|| {
            let width = canvas.width.to_string();
            let height = canvas.height.to_string();
            let label = tr!(
                "overlays_preview_label",
                width = width.as_str(),
                height = height.as_str()
            );
            div()
                .flex_none()
                .child(section_label(label.to_uppercase(), palette, cx))
        });
        let scale_switch = page.then(|| self.render_scale_switch(palette, cx));
        let open_button = page.then(|| {
            ghost_button_with_icon(Icon::ExternalLink, tr!("overlays_preview_open"), palette)
                .disabled(!served)
                .on_click(
                    "overlays-open-preview",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.open_preview_page(cx)),
                )
        });

        div()
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .pb(spacing(Spacing::Sm, density))
            .children(size_label)
            .children(scale_switch)
            .child(div().flex_1().min_w(px(0.0)))
            .children(wire_button)
            .children(run_button)
            .children(open_button)
            .child(
                div()
                    .id("overlays-send-test-hint")
                    .flex_none()
                    .tooltip(tooltip_builder(tr!("overlays_test_send_hint")))
                    .child(
                        ghost_button_with_icon(Icon::Eye, tr!("overlays_test_send"), palette)
                            .disabled(self.is_sending() || !test_fire_ok)
                            .on_click(
                                "overlays-send-test",
                                cx.listener(|this, _: &ClickEvent, _, cx| this.send_test(cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_run_linked(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let linked = self.wiring.view.read(cx).linked_actions();
        let hint = match linked {
            LinkedActions::Unlinked => tr!("overlays_run_linked_hint_none"),
            LinkedActions::One(_) => tr!("overlays_run_linked_hint_one"),
            LinkedActions::Several => tr!("overlays_run_linked_hint_several"),
        };
        let runs = self.wiring.runs.clone();
        div()
            .id("overlays-run-linked-hint")
            .flex_none()
            .tooltip(tooltip_builder(hint))
            .child(
                ghost_button_with_icon(Icon::PlayerPlay, tr!("overlays_run_linked"), palette)
                    .disabled(linked == LinkedActions::Unlinked)
                    .on_click(
                        "overlays-run-linked",
                        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                            runs.update(cx, |host, cx| host.run_linked(linked, window, cx));
                        },
                    ),
            )
            .into_any_element()
    }

    fn render_scale_switch(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let zoom = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.set_scale(PreviewScale::Zoom, cx);
        });
        let truthful = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.set_scale(PreviewScale::True, cx);
        });

        div()
            .flex_none()
            .child(
                segmented(
                    vec![
                        segment(
                            "overlays-scale-true",
                            tr!("overlays_preview_scale_true"),
                            self.stage.scale == PreviewScale::True,
                            truthful,
                        ),
                        segment(
                            "overlays-scale-zoom",
                            tr!("overlays_preview_scale_zoom"),
                            self.stage.scale == PreviewScale::Zoom,
                            zoom,
                        ),
                    ],
                    palette,
                )
                .subtle(palette),
            )
            .into_any_element()
    }

    fn render_arena(
        &self,
        composition: &PreviewComposition,
        plan: ElementPlan,
        glyphs: StageGlyphs,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let view = cx.entity().downgrade();
        let arena = div()
            .flex_1()
            .min_h(STAGE_MIN_H)
            .w_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .child(
                canvas(
                    move |bounds: Bounds<Pixels>, _window, cx| {
                        #[expect(
                            clippy::let_underscore_must_use,
                            reason = "the view may close before the result arrives"
                        )]
                        let _ = view.update(cx, |this, cx| this.set_stage_area(bounds.size, cx));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );

        let Some(fit) = self
            .stage
            .area
            .and_then(|area| fit_canvas(area, composition.canvas))
        else {
            return arena.into_any_element();
        };

        arena
            .child(render_canvas(
                composition,
                plan,
                fit,
                self.stage.scale,
                &glyphs,
                density,
                cx,
            ))
            .into_any_element()
    }

    fn render_hints(
        &self,
        definition: &OverlayDefinition,
        served: bool,
        palette: &ForgePalette,
        cx: &App,
    ) -> AnyElement {
        let stopped = (!served).then(|| {
            hint_row(
                Icon::AlertTriangle,
                palette.text_faint,
                tr!("overlays_url_not_served"),
                palette.text_faint,
                cx,
            )
        });

        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .gap(HINT_GAP)
            .pt(HINT_TOP)
            .child(hint_row(
                Icon::Browser,
                palette.text_faint,
                tr!("overlays_preview_browser_counts"),
                palette.text_faint,
                cx,
            ))
            .children(stopped)
            .children(self.render_delivery_hint(definition, palette, cx))
            .into_any_element()
    }

    fn render_delivery_hint(
        &self,
        definition: &OverlayDefinition,
        palette: &ForgePalette,
        cx: &App,
    ) -> Option<AnyElement> {
        let run = self
            .stage
            .fire
            .as_ref()
            .filter(|run| run.overlay == definition.id)?;

        let (glyph, tint, message) = match delivery_hint(&run.phase, self.served.running) {
            DeliveryHint::Sending => (
                Icon::PlayerPlay,
                palette.text_muted,
                tr!("overlays_test_sending"),
            ),
            DeliveryHint::Delivered { sources } => (
                Icon::CircleCheck,
                palette.success,
                tr!(
                    "overlays_test_delivered",
                    count = i64::try_from(sources).unwrap_or(i64::MAX)
                ),
            ),
            DeliveryHint::OnlyPreview { tabs } => (
                Icon::InfoCircle,
                palette.warning,
                tr!(
                    "overlays_test_preview_only",
                    count = i64::try_from(tabs).unwrap_or(i64::MAX)
                ),
            ),
            DeliveryHint::NoBrowserSource => (
                Icon::AlertTriangle,
                palette.warning,
                tr!("overlays_test_no_browser_source"),
            ),
            DeliveryHint::Undelivered => (
                Icon::AlertTriangle,
                palette.warning,
                tr!("overlays_test_undelivered"),
            ),
        };

        Some(hint_row(glyph, tint, message, tint, cx).into_any_element())
    }
}

fn render_canvas(
    composition: &PreviewComposition,
    plan: ElementPlan,
    fit: CanvasFit,
    mode: PreviewScale,
    glyphs: &StageGlyphs,
    density: Density,
    cx: &App,
) -> AnyElement {
    let palette = &cx.palette();
    let scale = Scale::new(
        match mode {
            PreviewScale::Zoom => ZOOM_FACTOR,
            PreviewScale::True => fit.scale,
        },
        plan.text_scale(),
    );
    let shape = composition.shape;
    let tint = palette.base;

    let stage = div()
        .flex_none()
        .w(fit.width)
        .h(fit.height)
        .relative()
        .overflow_hidden()
        .rounded(STAGE_RADIUS)
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .bg(palette.shell)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _prepaint, window, _cx| {
                    paint_checkerboard(bounds, tint, window);
                },
            )
            .absolute()
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .top(CANVAS_NOTE_TOP)
                .left(CANVAS_NOTE_LEFT)
                .font_family(cx.mono_family())
                .text_size(CANVAS_NOTE_FS)
                .text_color(palette.text_faint)
                .opacity(CANVAS_NOTE_OPACITY)
                .child(tr!("overlays_preview_canvas_note")),
        );

    let inset = MarginInset::of(composition.margins, fit);
    let plan = plan.within(inset.room(fit));
    let mut content = div()
        .absolute()
        .top(inset.top)
        .right(inset.right)
        .bottom(inset.bottom)
        .left(inset.left)
        .flex()
        .flex_row();

    if !fills_canvas(shape) {
        content = match composition.position {
            PreviewPosition::Top => content.items_start(),
            PreviewPosition::Center => content.items_center(),
            PreviewPosition::Bottom => content.items_end(),
        };
        content = if centers_horizontally(shape) {
            content.justify_center()
        } else {
            content.justify_start()
        };
    }

    let guide = inset.visible().then(|| {
        div()
            .absolute()
            .top(inset.top)
            .right(inset.right)
            .bottom(inset.bottom)
            .left(inset.left)
            .border(BORDER_THIN)
            .border_dashed()
            .border_color(palette.border_regular)
    });

    stage
        .children(guide)
        .child(content.child(render_composition(
            composition,
            plan,
            scale,
            glyphs,
            palette,
            density,
            cx,
        )))
        .into_any_element()
}

#[derive(Clone, Copy)]
struct MarginInset {
    top: Pixels,
    right: Pixels,
    bottom: Pixels,
    left: Pixels,
}

impl MarginInset {
    fn of(margins: ContentMargins, fit: CanvasFit) -> Self {
        let share = |extent: Pixels, percent: u32| extent * (percent as f32 / PERCENT);
        Self {
            top: share(fit.height, margins.top),
            right: share(fit.width, margins.right),
            bottom: share(fit.height, margins.bottom),
            left: share(fit.width, margins.left),
        }
    }

    fn room(self, fit: CanvasFit) -> Size<Pixels> {
        Size {
            width: (fit.width - self.left - self.right).max(px(0.0)),
            height: (fit.height - self.top - self.bottom).max(px(0.0)),
        }
    }

    fn visible(self) -> bool {
        [self.top, self.right, self.bottom, self.left]
            .iter()
            .any(|side| *side > px(0.0))
    }
}

fn paint_checkerboard(bounds: Bounds<Pixels>, tint: Rgba, window: &mut Window) {
    let cell = f32::from(CHECKER_CELL);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if cell <= 0.0 || width <= 0.0 || height <= 0.0 {
        return;
    }

    let columns = (width / cell).ceil() as usize;
    let rows = (height / cell).ceil() as usize;
    let left = f32::from(bounds.origin.x);
    let top = f32::from(bounds.origin.y);

    for row in 0..rows {
        for column in 0..columns {
            if (row + column).is_multiple_of(2) {
                continue;
            }
            let offset_x = column as f32 * cell;
            let offset_y = row as f32 * cell;
            let square = Bounds {
                origin: point(px(left + offset_x), px(top + offset_y)),
                size: size(
                    px(cell.min(width - offset_x)),
                    px(cell.min(height - offset_y)),
                ),
            };
            window.paint_quad(fill(square, tint));
        }
    }
}

fn hint_row(
    glyph: Icon,
    tint: Rgba,
    message: String,
    text_color: Rgba,
    cx: &App,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(HINT_GAP)
        .child(icon(glyph, HINT_GLYPH, tint))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(HINT_FS)
                .text_color(text_color)
                .child(message),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn landed(delivery: OverlayDelivery) -> TestFirePhase {
        TestFirePhase::Landed {
            content: OverlayConfig::new(),
            delivery,
        }
    }

    const FIT_W: f32 = 400.0;
    const FIT_H: f32 = 200.0;
    const TOLERANCE: f32 = 0.001;

    fn fit() -> CanvasFit {
        CanvasFit {
            width: px(FIT_W),
            height: px(FIT_H),
            scale: 1.0,
        }
    }

    fn sides(inset: MarginInset) -> [f32; 4] {
        [inset.top, inset.right, inset.bottom, inset.left].map(f32::from)
    }

    mod delivery_hint {
        use rstest::rstest;

        use super::*;

        #[rstest]
        fn ignores_server_state_once_page_reached(
            #[values(
                (TestFirePhase::Sending, DeliveryHint::Sending),
                (landed(OverlayDelivery::Delivered { sources: 3 }), DeliveryHint::Delivered { sources: 3 }),
                (landed(OverlayDelivery::OnlyPreview { tabs: 2 }), DeliveryHint::OnlyPreview { tabs: 2 })
            )]
            fire: (TestFirePhase, DeliveryHint),
            #[values(false, true)] server_running: bool,
        ) {
            let (phase, expected) = fire;

            assert_eq!(delivery_hint(&phase, server_running), expected);
        }

        #[rstest]
        #[case::server_running_blames_browser_source(true, DeliveryHint::NoBrowserSource)]
        #[case::server_stopped_undelivered(false, DeliveryHint::Undelivered)]
        fn no_page_received(#[case] server_running: bool, #[case] expected: DeliveryHint) {
            assert_eq!(
                delivery_hint(&landed(OverlayDelivery::NoPage), server_running),
                expected
            );
        }
    }

    mod margin_inset {
        use rstest::rstest;

        use super::*;

        #[test]
        fn insets_each_side_by_percent_of_matching_extent() {
            let inset = MarginInset::of(
                ContentMargins {
                    top: 10,
                    right: 25,
                    bottom: 45,
                    left: 0,
                },
                fit(),
            );

            let expected = [FIT_H * 0.10, FIT_W * 0.25, FIT_H * 0.45, 0.0];
            let off: Vec<(f32, f32)> = sides(inset)
                .into_iter()
                .zip(expected)
                .filter(|(got, want)| (got - want).abs() >= TOLERANCE)
                .collect();
            assert_eq!(off, Vec::new());
        }

        #[rstest]
        #[case::no_margins(ContentMargins::NONE, false)]
        #[case::top_inset(ContentMargins { top: 1, ..ContentMargins::NONE }, true)]
        #[case::left_inset(ContentMargins { left: 1, ..ContentMargins::NONE }, true)]
        fn guide_shows_only_when_side_inset(
            #[case] margins: ContentMargins,
            #[case] visible: bool,
        ) {
            assert_eq!(MarginInset::of(margins, fit()).visible(), visible);
        }
    }
}
