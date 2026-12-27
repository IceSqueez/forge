use forge_components::BORDER_THIN;
use forge_components::Language;
use forge_components::OverflowRevealingFocus;
use forge_components::design_rems;
use forge_components::{
    ActivePresentation, Density, FONT_SM, FONT_XS, FONT_XXS, ForgePalette, Icon, KeyActivated,
    ModalSize, Radius, Spacing, error_row, fmt_display_relative, highlighted_text, icon,
    integration_disabled_reason, modal, overlay, radius, scaled, spacing, status_dot,
    tooltip_builder, tr,
};
use forge_form_kit::parse_variable_segments;
use forge_registry::TriggerRegistry;
use forge_types::{
    ActionId, ExecutionContext, ExecutionMetadata, ExecutionOutcome, IntegrationId, RehearsalKind,
    SubActionOutcome, SubActionTelemetry,
};
use forge_ui_base::Loadable;
use forge_ui_base::RepoFailure;
use forge_ui_base::integration_name;
use forge_ui_base::{ResolvedText, resolve_user_text};
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, EventEmitter, Pixels, Rems, Rgba,
    SharedString, Window, div, prelude::*, px,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

fn run_duration_label(ctx: &ExecutionContext) -> String {
    match ctx.completed_at {
        Some(done) => {
            let ms = (done - ctx.started_at).whole_milliseconds().max(0);
            tr!("action_editor_run_history_duration_ms", count = ms)
        }
        None => "-".to_owned(),
    }
}

const RAIL_ROW_GAP: Pixels = px(2.0);
const CHIP_PAD_V: Pixels = px(1.0);
const MODAL_W: Rems = design_rems(880.0);
const BODY_H: Rems = design_rems(560.0);
const RAIL_W: Rems = design_rems(220.0);
const RAIL_ENTRY_GAP: Pixels = px(8.0);
const RAIL_ENTRY_PAD_H: Pixels = px(8.0);
const ROW_DOT: Rems = design_rems(7.0);
const STEP_DOT: Rems = design_rems(5.0);
const STEP_NEST_INDENT: Pixels = px(14.0);
const EMPTY_GLYPH: Rems = design_rems(26.0);
const CHIP_RADIUS: Rems = radius(Radius::Sm);
const RAIL_DISABLED_GLYPH: Rems = design_rems(10.0);

pub struct RunHistoryDismissed;

pub struct RunHistoryOpenIntegration(pub IntegrationId);

fn disabled_integration_of(ctx: &ExecutionContext) -> Option<&IntegrationId> {
    ctx.telemetry.iter().find_map(|step| match &step.outcome {
        SubActionOutcome::IntegrationDisabled(integration) => Some(integration),
        _ => None,
    })
}

fn step_status(
    step: &SubActionTelemetry,
    palette: &ForgePalette,
) -> (Rgba, String, Option<ResolvedText>) {
    match &step.outcome {
        SubActionOutcome::Success => (
            palette.success,
            tr!("action_editor_run_history_step_ok"),
            None,
        ),
        SubActionOutcome::Failed(_) => (
            palette.danger,
            tr!("action_editor_run_history_step_failed"),
            step.outcome
                .failure_reason()
                .map(|reason| resolve_user_text(&reason)),
        ),
        SubActionOutcome::IntegrationDisabled(_) => (
            palette.danger,
            tr!("action_editor_run_history_step_failed"),
            None,
        ),
        SubActionOutcome::Skipped(message) => (
            palette.text_muted,
            tr!("action_editor_run_history_step_skipped"),
            Some(resolve_user_text(message)),
        ),
    }
}

fn disabled_reason_link(
    element_id: ElementId,
    integration: &IntegrationId,
    palette: &ForgePalette,
    cx: &mut Context<RunHistoryModal>,
) -> AnyElement {
    let density = cx.density();
    let target = integration.clone();
    div()
        .id(element_id)
        .flex_none()
        .cursor_pointer()
        .child(integration_disabled_reason(
            tr!(
                "action_editor_run_history_integration_disabled",
                name = integration_name(integration).to_string()
            ),
            palette,
            density,
            cx,
        ))
        .tooltip(tooltip_builder(tr!(
            "action_editor_run_history_open_integration",
            name = integration_name(integration).to_string()
        )))
        .key_activated(palette.text_primary)
        .on_click(
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_integration(target.clone(), cx)
            }),
        )
        .into_any_element()
}

pub struct RunHistoryModal {
    subtitle: SharedString,
    trigger_registry: Arc<TriggerRegistry>,
    action_names: HashMap<ActionId, SharedString>,
    load: Loadable<Vec<ExecutionContext>>,
    selected: usize,
    argument_listings: Vec<Option<String>>,
    structured_values: HashSet<String>,
}

fn argument_listing(ctx: &ExecutionContext) -> Option<String> {
    if ctx.arg_stack_snapshot.is_empty() {
        return None;
    }
    let object = ctx
        .arg_stack_snapshot
        .iter()
        .map(|(name, value)| (name.clone(), value.to_plain_json()))
        .collect();
    serde_json::to_string_pretty(&serde_json::Value::Object(object)).ok()
}

fn is_structured_json(value: &str) -> bool {
    matches!(
        serde_json::from_str::<serde_json::Value>(value),
        Ok(serde_json::Value::Array(_) | serde_json::Value::Object(_))
    )
}

fn structured_step_values(runs: &[ExecutionContext]) -> HashSet<String> {
    runs.iter()
        .flat_map(|run| &run.telemetry)
        .flat_map(|step| step.args_in.values().chain(step.produced.values()))
        .filter(|value| is_structured_json(value))
        .cloned()
        .collect()
}

impl EventEmitter<RunHistoryDismissed> for RunHistoryModal {}

impl EventEmitter<RunHistoryOpenIntegration> for RunHistoryModal {}

impl RunHistoryModal {
    pub fn new(subtitle: impl Into<SharedString>, trigger_registry: Arc<TriggerRegistry>) -> Self {
        Self {
            subtitle: subtitle.into(),
            trigger_registry,
            action_names: HashMap::new(),
            load: Loadable::Loading,
            selected: 0,
            argument_listings: Vec::new(),
            structured_values: HashSet::new(),
        }
    }

    #[must_use]
    pub fn with_action_names(mut self, names: HashMap<ActionId, SharedString>) -> Self {
        self.action_names = names;
        self
    }

    fn trigger_glyph_and_name(&self, trigger_kind: Option<&str>) -> (Icon, String) {
        let descriptor = trigger_kind.and_then(|kind| self.trigger_registry.get(kind));
        let glyph = Icon::from_name(descriptor.map(|kind| kind.icon_name()).unwrap_or("bolt"));
        let name = descriptor
            .map(forge_form_kit::trigger_name)
            .unwrap_or_else(|| tr!("action_editor_run_history_trigger_fallback"));
        (glyph, name)
    }

    fn scheduled_by_label(&self, scheduled_by: Option<ActionId>) -> SharedString {
        match scheduled_by {
            Some(id) => match self.action_names.get(&id) {
                Some(name) => tr!(
                    "action_editor_run_history_scheduled_by",
                    name = name.to_string()
                )
                .into(),
                None => tr!("action_editor_run_history_scheduled_by_removed").into(),
            },
            None => tr!("action_editor_run_history_scheduled").into(),
        }
    }

    pub fn set_runs(&mut self, runs: Vec<ExecutionContext>, cx: &mut Context<Self>) {
        self.argument_listings = runs.iter().map(argument_listing).collect();
        self.structured_values = structured_step_values(&runs);
        self.load = Loadable::Loaded(runs);
        self.selected = 0;
        cx.notify();
    }

    pub fn set_error(&mut self, failure: RepoFailure, cx: &mut Context<Self>) {
        self.load = Loadable::Failed(failure);
        self.selected = 0;
        cx.notify();
    }

    fn select_run(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        cx.notify();
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        cx.emit(RunHistoryDismissed);
    }

    pub(crate) fn open_integration(&mut self, integration: IntegrationId, cx: &mut Context<Self>) {
        cx.emit(RunHistoryOpenIntegration(integration));
    }

    fn render_loading(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .py(spacing(Spacing::Lg, density))
            .font_family(cx.body_family())
            .text_size(FONT_SM)
            .text_color(palette.text_muted)
            .child(tr!("action_editor_run_history_loading"))
            .into_any_element()
    }

    fn render_failed(
        &self,
        message: String,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        div()
            .w_full()
            .p(spacing(Spacing::Md, density))
            .child(error_row(message.clone(), palette, density, cx))
            .into_any_element()
    }

    fn render_empty(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .py(spacing(Spacing::Lg, density))
            .child(icon(Icon::History, EMPTY_GLYPH, palette.text_faint))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_SM)
                    .text_color(palette.text_secondary)
                    .child(tr!("action_editor_run_history_empty_title")),
            )
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_muted)
                    .child(tr!("action_editor_run_history_empty_hint")),
            )
            .into_any_element()
    }

    fn render_master_detail(
        &self,
        runs: &[ExecutionContext],
        selected: usize,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let selected = selected.min(runs.len().saturating_sub(1));

        let mut rail = div()
            .id("actions-history-rail")
            .flex_none()
            .w(RAIL_W)
            .h_full()
            .flex()
            .flex_col()
            .gap(scaled(RAIL_ROW_GAP, density))
            .pr(spacing(Spacing::Sm, density))
            .overflow_y_revealing_focus()
            .border_r(BORDER_THIN)
            .border_color(palette.border_regular);
        for (index, ctx) in runs.iter().enumerate() {
            rail = rail.child(self.render_rail_entry(index, ctx, index == selected, palette, cx));
        }

        let detail = div()
            .id("actions-history-detail")
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_y_revealing_focus()
            .pl(spacing(Spacing::Md, density))
            .child(self.render_detail(&runs[selected], palette, cx));

        div()
            .w_full()
            .h(BODY_H)
            .min_h_0()
            .flex()
            .child(rail)
            .child(detail)
            .into_any_element()
    }

    fn render_rail_entry(
        &self,
        index: usize,
        ctx: &ExecutionContext,
        active: bool,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let dot_color = match &ctx.outcome {
            ExecutionOutcome::Success => palette.success,
            ExecutionOutcome::Failed(_) => palette.danger,
            ExecutionOutcome::Cancelled => palette.text_muted,
        };
        let when = fmt_display_relative(Some(ctx.started_at));
        let duration = run_duration_label(ctx);
        let (bg, time_color) = if active {
            (palette.surface_overlay, palette.text_primary)
        } else {
            (gpui::transparent_black().into(), palette.text_secondary)
        };
        let hover_bg = palette.surface_overlay;

        div()
            .id(SharedString::from(format!("actions-history-rail-{index}")))
            .flex()
            .items_center()
            .gap(scaled(RAIL_ENTRY_GAP, density))
            .w_full()
            .py(spacing(Spacing::Xs, density))
            .px(scaled(RAIL_ENTRY_PAD_H, density))
            .rounded(radius(Radius::Sm))
            .bg(bg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_run(index, cx)))
            .child(status_dot(dot_color, ROW_DOT))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(time_color)
                    .child(when),
            )
            .children(
                disabled_integration_of(ctx)
                    .map(|_| icon(Icon::PlugOff, RAIL_DISABLED_GLYPH, palette.danger)),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_muted)
                    .child(duration),
            )
            .into_any_element()
    }

    fn render_detail(
        &self,
        ctx: &ExecutionContext,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let (badge_color, badge_label, error_message) = match &ctx.outcome {
            ExecutionOutcome::Success => (
                palette.success,
                tr!("action_editor_run_history_outcome_success"),
                None,
            ),
            ExecutionOutcome::Failed(message) => (
                palette.danger,
                tr!("action_editor_run_history_outcome_failed"),
                Some(resolve_user_text(message)),
            ),
            ExecutionOutcome::Cancelled => (
                palette.text_muted,
                tr!("action_editor_run_history_outcome_cancelled"),
                None,
            ),
        };

        let top = Self::run_detail_top(ctx, badge_color, badge_label, palette, cx);

        let step_failed = ctx.telemetry.iter().any(|step| step.outcome.is_failure());

        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .child(top)
            .child(self.render_run_trigger(ctx, palette, density, cx));
        if let Some(message) = error_message
            && !step_failed
        {
            col = col.child(
                resolved_message_block(message, palette.danger, palette, cx)
                    .pl(ROW_DOT + spacing(Spacing::Xs, density)),
            );
        }
        if !ctx.telemetry.is_empty() {
            let mut steps = div()
                .flex()
                .flex_col()
                .gap(spacing(Spacing::Xxs, density))
                .pt(spacing(Spacing::Xs, density))
                .mt(spacing(Spacing::Xs, density))
                .pl(ROW_DOT + spacing(Spacing::Xs, density))
                .border_t(BORDER_THIN)
                .border_color(palette.border_regular);
            for (index, step) in ctx.telemetry.iter().enumerate() {
                steps = steps.child(self.render_telemetry_row(index, step, palette, cx));
            }
            col = col.child(steps);
        }
        col.into_any_element()
    }

    fn run_detail_top(
        ctx: &ExecutionContext,
        badge_color: Rgba,
        badge_label: String,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let density = cx.density();
        let when = fmt_display_relative(Some(ctx.started_at));
        let duration = run_duration_label(ctx);
        let badge = match disabled_integration_of(ctx) {
            Some(integration) => disabled_reason_link(
                ElementId::Name("run-history-disabled-run".into()),
                integration,
                palette,
                cx,
            ),
            None => div()
                .flex_shrink_0()
                .py(scaled(CHIP_PAD_V, density))
                .px(spacing(Spacing::Xs, density))
                .rounded(CHIP_RADIUS)
                .bg(palette.surface_overlay)
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .text_color(badge_color)
                .child(badge_label)
                .into_any_element(),
        };

        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(status_dot(badge_color, ROW_DOT))
            .child(
                div()
                    .flex_1()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(when),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_muted)
                    .child(duration),
            )
            .child(badge)
    }

    fn render_run_trigger(
        &self,
        ctx: &ExecutionContext,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let (glyph, label): (Icon, SharedString) = match &ctx.metadata {
            ExecutionMetadata::Trigger { trigger_kind, .. } => {
                let (glyph, trigger) = self.trigger_glyph_and_name(trigger_kind.as_deref());
                (glyph, trigger.into())
            }
            ExecutionMetadata::Rehearsal {
                trigger_kind,
                rehearsal,
                ..
            } => {
                let (glyph, trigger) = self.trigger_glyph_and_name(trigger_kind.as_deref());
                let label = match rehearsal {
                    RehearsalKind::TestRun => {
                        tr!("action_editor_run_history_test_run", trigger = trigger)
                    }
                    RehearsalKind::Replay => {
                        tr!("action_editor_run_history_replay", trigger = trigger)
                    }
                };
                (glyph, label.into())
            }
            ExecutionMetadata::QuickAction { label, .. } => {
                (Icon::LayoutGrid, SharedString::from(label.clone()))
            }
            ExecutionMetadata::Scheduled {
                scheduled_by_action,
                ..
            } => (Icon::Clock, self.scheduled_by_label(*scheduled_by_action)),
        };

        let header = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(icon(glyph, FONT_XS, palette.text_muted))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_secondary)
                    .child(label),
            );

        let mut section = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .pl(ROW_DOT + spacing(Spacing::Xs, density))
            .child(header);

        if let Some(Some(json)) = self.argument_listings.get(self.selected) {
            section = section.child(
                div()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .pl(spacing(Spacing::Xs, density))
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_muted)
                    .child(highlighted_text(Language::Json, json.clone(), palette)),
            );
        }

        section.into_any_element()
    }

    fn render_telemetry_row(
        &self,
        index: usize,
        step: &SubActionTelemetry,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let nested = step.is_nested();
        let (status_color, status_label, message) = step_status(step, palette);

        let line = Self::telemetry_line(index, step, status_color, status_label, palette, cx);

        let mut row = div().flex().flex_col().gap(spacing(Spacing::Xxs, density));
        if nested {
            row = row.pl(scaled(STEP_NEST_INDENT, density));
        }
        row = row.child(line);

        for (name, value) in &step.args_in {
            row = row.child(self.render_io_var(
                tr!("action_editor_run_history_step_args_in"),
                name,
                value,
                palette.text_muted,
                density,
                cx,
            ));
        }

        for (name, value) in &step.produced {
            row = row.child(self.render_io_var(
                tr!("action_editor_run_history_step_produced"),
                name,
                value,
                palette.warning,
                density,
                cx,
            ));
        }

        if let Some(text) = message {
            row = row.child(
                resolved_message_block(text, status_color, palette, cx).pl(spacing(
                    Spacing::Lg,
                    density,
                ) + spacing(
                    Spacing::Xs,
                    density,
                )),
            );
        }
        row.into_any_element()
    }

    fn telemetry_line(
        index: usize,
        step: &SubActionTelemetry,
        status_color: Rgba,
        status_label: String,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let density = cx.density();
        let marker = step.position.top_level().map_or_else(
            || tr!("action_editor_run_history_step_nested"),
            |index| format!("#{}", index + 1),
        );

        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(
                div()
                    .flex_shrink_0()
                    .w(spacing(Spacing::Lg, density))
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_faint)
                    .child(marker),
            )
            .child(status_dot(status_color, STEP_DOT))
            .child(
                div()
                    .flex_1()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_secondary)
                    .child(step.kind.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_muted)
                    .child(tr!(
                        "action_editor_run_history_duration_ms",
                        count = i64::try_from(step.duration_ms).unwrap_or(i64::MAX)
                    )),
            )
            .child(match &step.outcome {
                SubActionOutcome::IntegrationDisabled(integration) => disabled_reason_link(
                    ElementId::NamedInteger("run-history-disabled-step".into(), index as u64),
                    integration,
                    palette,
                    cx,
                ),
                _ => div()
                    .flex_shrink_0()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(status_color)
                    .child(status_label)
                    .into_any_element(),
            })
    }

    fn render_io_var(
        &self,
        tag: impl Into<SharedString>,
        name: &str,
        value: &str,
        name_color: Rgba,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let palette = &cx.palette();
        let io_indent = spacing(Spacing::Lg, density) + spacing(Spacing::Xs, density);
        let value = if value.is_empty() { "\"\"" } else { value };
        let multiline = value.contains('\n') || self.structured_values.contains(value);

        let mut head = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_muted)
                    .child(tag.into()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(name_color)
                    .child(name.to_owned()),
            );

        if !multiline {
            let is_string = value.len() >= 2 && value.starts_with('"') && value.ends_with('"');
            let mut value_el = div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_wrap()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS);
            if is_string {
                for (chunk, is_var) in parse_variable_segments(value) {
                    let color = if is_var {
                        palette.warning
                    } else {
                        palette.success
                    };
                    value_el = value_el.child(div().text_color(color).child(chunk.to_owned()));
                }
            } else {
                value_el = value_el
                    .text_color(palette.text_secondary)
                    .child(value.to_owned());
            }
            head = head.child(value_el);
            return div()
                .pl(io_indent)
                .min_w(px(0.))
                .overflow_hidden()
                .child(head)
                .into_any_element();
        }

        div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .pl(io_indent)
            .min_w(px(0.))
            .overflow_hidden()
            .child(head)
            .child(
                div()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .pl(spacing(Spacing::Xs, density))
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_secondary)
                    .child(highlighted_text(Language::Json, value.to_owned(), palette)),
            )
            .into_any_element()
    }
}

impl Render for RunHistoryModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();
        let palette = &palette;

        let has_runs = self.load.loaded().is_some_and(|runs| !runs.is_empty());
        let body = match &self.load {
            Loadable::Loading => self.render_loading(palette, density, cx),
            Loadable::Failed(failure) => self.render_failed(
                tr!("action_editor_run_history_failed", error = failure.text()),
                palette,
                density,
                cx,
            ),
            Loadable::Loaded(runs) if runs.is_empty() => self.render_empty(palette, density, cx),
            Loadable::Loaded(runs) => self.render_master_detail(runs, self.selected, palette, cx),
        };

        let mut card = modal(tr!("action_editor_run_history_title"), body, palette)
            .size(ModalSize::Lg)
            .header_icon(Icon::History, palette.brand)
            .subtitle(self.subtitle.clone())
            .on_close(
                "actions-history-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss(cx)),
            );
        if has_runs {
            card = card.width(MODAL_W).body_scrolls_itself();
        }

        let view = cx.entity();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(overlay(card, palette).on_dismiss(
                "actions-history-scrim",
                move |_window, cx| {
                    view.update(cx, |this, cx| this.dismiss(cx));
                },
            ))
    }
}

fn resolved_message_block(
    text: ResolvedText,
    color: Rgba,
    palette: &ForgePalette,
    cx: &App,
) -> gpui::Div {
    let block = div()
        .flex()
        .flex_col()
        .font_family(cx.mono_family())
        .text_size(FONT_XXS)
        .text_color(color)
        .child(text.primary);
    match text.secondary {
        Some(detail) => block.child(div().text_color(palette.text_faint).child(detail)),
        None => block,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::{ActionId, EventId};
    use gpui::{Entity, Subscription, TestAppContext, size};
    use time::OffsetDateTime;

    use super::*;
    use crate::test_support::install_language;
    use forge_ui_base::test_support::{
        ClickArea, FORMAT_ISOLATES, click_grid, install_presentation,
    };

    fn run(outcomes: Vec<SubActionOutcome>) -> ExecutionContext {
        ExecutionContext {
            action_id: ActionId::new(),
            data_origin: Default::default(),
            metadata: ExecutionMetadata::Trigger {
                event_id: EventId::new(),
                trigger_kind: None,
            },
            arg_stack_snapshot: BTreeMap::new(),
            started_at: OffsetDateTime::UNIX_EPOCH,
            completed_at: None,
            telemetry: outcomes
                .into_iter()
                .enumerate()
                .map(|(index, outcome)| SubActionTelemetry {
                    position: forge_types::StepPosition::TopLevel(index),
                    kind: "stub.step".to_owned(),
                    started_at: OffsetDateTime::UNIX_EPOCH,
                    duration_ms: 0,
                    outcome,
                    args_in: BTreeMap::new(),
                    produced: BTreeMap::new(),
                })
                .collect(),
            outcome: ExecutionOutcome::Success,
        }
    }

    mod disabled_integration_of {
        use rstest::rstest;

        use super::*;

        #[test]
        fn returns_first_disabled_integration() {
            let ctx = run(vec![
                SubActionOutcome::Success,
                SubActionOutcome::IntegrationDisabled(IntegrationId::new("obs")),
                SubActionOutcome::IntegrationDisabled(IntegrationId::new("twitch")),
            ]);

            assert_eq!(
                disabled_integration_of(&ctx),
                Some(&IntegrationId::new("obs"))
            );
        }

        #[rstest]
        #[case::mixed_outcomes(vec![
            SubActionOutcome::Success,
            SubActionOutcome::Failed(
                forge_types::VerbatimText::new("integration disabled: obs").into(),
            ),
            SubActionOutcome::Skipped(forge_types::VerbatimText::new("condition false").into()),
        ])]
        #[case::no_telemetry(Vec::new())]
        fn returns_none_when_no_integration_disabled(#[case] outcomes: Vec<SubActionOutcome>) {
            assert_eq!(disabled_integration_of(&run(outcomes)), None);
        }
    }

    struct Opened {
        targets: Vec<IntegrationId>,
        _sub: Subscription,
    }

    const WINDOW_W: f32 = 1200.0;
    const WINDOW_H: f32 = 800.0;
    const DETAIL_BAND: std::ops::Range<f32> = 120.0..260.0;
    const SCAN_STEP_X: f32 = 12.0;
    const SCAN_STEP_Y: f32 = 6.0;

    #[gpui::test]
    fn clicking_disabled_badge_asks_to_open_its_integration(cx: &mut TestAppContext) {
        install_presentation(cx);
        let (modal, vcx) = cx.add_window_view(|_, _| {
            RunHistoryModal::new("Scene", Arc::new(TriggerRegistry::new()))
        });
        let opened: Entity<Opened> = vcx.update(|_, cx| {
            cx.new(|cx| Opened {
                targets: Vec::new(),
                _sub: cx.subscribe(
                    &modal,
                    |opened: &mut Opened, _, event: &RunHistoryOpenIntegration, _| {
                        opened.targets.push(event.0.clone());
                    },
                ),
            })
        });
        modal.update(vcx, |modal, cx| {
            modal.set_runs(
                vec![run(vec![SubActionOutcome::IntegrationDisabled(
                    IntegrationId::new("obs"),
                )])],
                cx,
            )
        });
        vcx.simulate_resize(size(px(WINDOW_W), px(WINDOW_H)));
        vcx.run_until_parked();

        click_grid(
            vcx,
            ClickArea {
                x: 0.0..WINDOW_W,
                y: DETAIL_BAND,
                step_x: SCAN_STEP_X,
                step_y: SCAN_STEP_Y,
            },
        );

        let targets = opened.read_with(vcx, |opened, _| opened.targets.clone());
        assert!(
            !targets.is_empty(),
            "no click reached the switched-off badge"
        );
        assert!(
            targets.iter().all(|id| *id == IntegrationId::new("obs")),
            "{targets:?}"
        );
    }

    mod scheduled_by_label {
        use rstest::rstest;

        use super::*;

        enum Scheduler {
            KnownAction,
            DeletedAction,
            NoSource,
        }

        #[rstest]
        #[case::known_action(Scheduler::KnownAction, "Scheduled by Raid alert")]
        #[case::deleted_action(Scheduler::DeletedAction, "Scheduled by a deleted action")]
        #[case::no_source(Scheduler::NoSource, "Scheduled run")]
        fn names_scheduler(#[case] scheduler: Scheduler, #[case] expected: &str) {
            install_language(forge_storage::Language::En);
            let source = ActionId::new();
            let modal = RunHistoryModal::new("Scene", Arc::new(TriggerRegistry::new()))
                .with_action_names(HashMap::from([(source, SharedString::from("Raid alert"))]));
            let scheduled_by = match scheduler {
                Scheduler::KnownAction => Some(source),
                Scheduler::DeletedAction => Some(ActionId::new()),
                Scheduler::NoSource => None,
            };

            let label = modal
                .scheduled_by_label(scheduled_by)
                .replace(FORMAT_ISOLATES, "");

            assert_eq!(label, expected);
        }
    }
}
