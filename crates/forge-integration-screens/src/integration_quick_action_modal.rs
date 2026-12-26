use forge_components::FONT_META;
use forge_components::FONT_ROW;
use forge_components::design_rems;
use gpui::Rems;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_components::{
    ActivePresentation, Density, ForgePalette, Icon, InputEvent, PickerEvent, PickerItem,
    destructive_button_with_icon, modal, overlay, primary_button_with_icon, scaled,
    secondary_button, tr,
};
use forge_platform_core::{
    BuiltinCurrentValues, BuiltinOptionSource, CollectionOutcome, OptionEntry, QuickAction,
    QuickActionFieldValue, RevisionWait,
};
use forge_types::SubActionStep;
use gpui::{
    App, ClickEvent, Context, Div, EventEmitter, Pixels, Rgba, SharedString, Task, Window, div,
    prelude::*, px,
};
use tokio::runtime::Handle;

use crate::integration_quick_actions::accent_color;
use crate::quick_action_controls::{
    ChoiceControl, ChoiceState, FieldControl, OptionListSupport, QuickField, QuickFieldControls,
    QuickFieldHandlers, QuickFieldIds, QuickFieldSeed,
};
use forge_form_kit::{option_failure_message, option_hint_text};
use forge_ui_base::Generation;
use forge_ui_base::user_text_string;

const TEXT_DEPENDENCY_DEBOUNCE: Duration = Duration::from_millis(400);
const CURRENT_VALUE_READ_DEADLINE: Duration = Duration::from_secs(4);
const MODAL_W: Rems = design_rems(440.0);
const CHOICE_GAP: Pixels = px(8.0);
const BODY_GAP: Pixels = px(12.0);
const FIELD_IDS: QuickFieldIds = QuickFieldIds {
    toggle: "qa-toggle",
    choice: "qa-choice",
    retry: "qa-retry",
};

pub(crate) enum QuickActionModalEvent {
    Run { step: SubActionStep, label: String },
    Cancel,
}

#[derive(Clone, Copy, PartialEq)]
enum ResolveMode {
    Load,
    Refresh,
}

pub(crate) struct QuickActionModal {
    label: String,
    glyph: Icon,
    accent: Rgba,
    destructive: bool,
    action: QuickAction,
    controls: QuickFieldControls,
    option_source: Option<Arc<dyn BuiltinOptionSource>>,
    rt_handle: Handle,
    text_resolve: Generation,
    pending_text_changes: Vec<usize>,
    _revision_watch: Option<Task<()>>,
    _current_read: Option<Task<()>>,
}

impl EventEmitter<QuickActionModalEvent> for QuickActionModal {}

impl QuickActionModal {
    pub(crate) fn new(
        action: QuickAction,
        option_source: Option<Arc<dyn BuiltinOptionSource>>,
        rt_handle: Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let palette = cx.palette();
        let accent = accent_color(action.accent, &palette);
        let glyph = Icon::from_name(action.icon.as_str());
        let label = user_text_string(&action.label);
        let destructive = action.destructive;

        let declared_lists = option_source
            .as_ref()
            .map(|source| source.option_lists())
            .unwrap_or_default();
        let seeds = action
            .fields
            .iter()
            .map(|spec| QuickFieldSeed {
                spec,
                initial: spec.default.as_ref(),
                max_chars: None,
            })
            .collect();
        let lists = OptionListSupport {
            declared: &declared_lists,
            unavailable: tr!("integration_qa_field_unavailable"),
        };
        let controls = QuickFieldControls::new(seeds, &lists, Self::on_field_event, cx);

        let revision_watch = option_source
            .as_ref()
            .filter(|_| {
                controls
                    .fields
                    .iter()
                    .any(|field| field.option_list().is_some())
            })
            .map(|source| {
                let mut revisions = source.revisions();
                cx.spawn(async move |this, cx| {
                    while revisions.changed().await == RevisionWait::Changed {
                        let refreshed = this.update(cx, |this, cx| {
                            this.resolve_option_lists(ResolveMode::Refresh, cx)
                        });
                        if refreshed.is_err() {
                            break;
                        }
                    }
                })
            });

        let mut modal = Self {
            label,
            glyph,
            accent,
            destructive,
            action,
            controls,
            option_source,
            rt_handle,
            text_resolve: Generation::default(),
            pending_text_changes: Vec::new(),
            _revision_watch: revision_watch,
            _current_read: None,
        };
        modal.resolve_option_lists(ResolveMode::Load, cx);
        modal
    }

    pub(crate) fn with_current_values(
        mut self,
        source: Option<Arc<dyn BuiltinCurrentValues>>,
        cx: &mut Context<Self>,
    ) -> Self {
        self.read_current_values(source, cx);
        self
    }

    fn read_current_values(
        &mut self,
        source: Option<Arc<dyn BuiltinCurrentValues>>,
        cx: &mut Context<Self>,
    ) {
        let keys = self.action.current_value_keys();
        let Some(source) = source.filter(|_| !keys.is_empty()) else {
            return;
        };
        for field in &mut self.controls.fields {
            field.awaiting_current = keys.contains(&field.key);
        }
        cx.notify();
        let reply = forge_ui_base::on_runtime(&self.rt_handle, async move {
            tokio::time::timeout(CURRENT_VALUE_READ_DEADLINE, source.read_current(&keys))
                .await
                .unwrap_or_default()
        });
        self._current_read = Some(cx.spawn(async move |this, cx| {
            let values = reply.await.unwrap_or_default();
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| this.apply_current_values(&values, cx));
        }));
    }

    fn apply_current_values(
        &mut self,
        values: &BTreeMap<String, QuickActionFieldValue>,
        cx: &mut Context<Self>,
    ) {
        let mut filled = Vec::new();
        for (index, (spec, field)) in self
            .action
            .fields
            .iter()
            .zip(self.controls.fields.iter_mut())
            .enumerate()
        {
            let awaited = std::mem::take(&mut field.awaiting_current);
            if !awaited || field.touched {
                continue;
            }
            let Some(value) = values
                .get(&spec.key)
                .filter(|value| spec.kind.accepts(value))
            else {
                continue;
            };
            if field.prefill(value, cx) {
                filled.push(index);
            }
        }
        for &index in &filled {
            self.controls.revalidate(index, cx);
        }
        cx.notify();
        for index in filled {
            self.resolve_dependents(index, cx);
        }
    }

    fn resolve_option_lists(&mut self, mode: ResolveMode, cx: &mut Context<Self>) {
        for index in 0..self.controls.fields.len() {
            self.resolve_option_list(index, mode, cx);
        }
    }

    fn resolve_dependents(&mut self, changed: usize, cx: &mut Context<Self>) {
        let Some(key) = self
            .controls
            .fields
            .get(changed)
            .map(|field| field.key.clone())
        else {
            return;
        };
        let dependents: Vec<usize> = self
            .controls
            .fields
            .iter()
            .enumerate()
            .filter(|(_, field)| {
                field
                    .option_list()
                    .is_some_and(|binding| binding.depends_on.contains(&key))
            })
            .map(|(index, _)| index)
            .collect();
        for index in dependents {
            self.resolve_option_list(index, ResolveMode::Load, cx);
        }
    }

    fn resolve_dependents_debounced(&mut self, changed: usize, cx: &mut Context<Self>) {
        if !self.pending_text_changes.contains(&changed) {
            self.pending_text_changes.push(changed);
        }
        let ticket = self.text_resolve.next();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(TEXT_DEPENDENCY_DEBOUNCE)
                .await;
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| {
                if !this.text_resolve.is_current(ticket) {
                    return;
                }
                for index in std::mem::take(&mut this.pending_text_changes) {
                    this.resolve_dependents(index, cx);
                }
            });
        })
        .detach();
    }

    fn dependency_values(
        &self,
        depends_on: &[String],
        cx: &Context<Self>,
    ) -> BTreeMap<String, QuickActionFieldValue> {
        self.controls
            .fields
            .iter()
            .filter(|field| depends_on.contains(&field.key))
            .map(|field| (field.key.clone(), modal_value(field, cx)))
            .collect()
    }

    fn resolve_option_list(&mut self, index: usize, mode: ResolveMode, cx: &mut Context<Self>) {
        let Some(source) = self.option_source.clone() else {
            return;
        };
        let Some(depends_on) = self
            .controls
            .fields
            .get(index)
            .and_then(QuickField::option_list)
            .map(|binding| binding.depends_on.clone())
        else {
            return;
        };
        let values = self.dependency_values(&depends_on, cx);
        let Some(FieldControl::Choice(choice)) = self
            .controls
            .fields
            .get_mut(index)
            .map(|field| &mut field.control)
        else {
            return;
        };
        let Some(binding) = choice.option_list.as_mut() else {
            return;
        };
        binding.ticket = binding.ticket.wrapping_add(1);
        let ticket = binding.ticket;
        let list = binding.list.clone();
        let reloads = mode == ResolveMode::Load || !matches!(choice.state, ChoiceState::Ready(_));
        if reloads {
            choice.state = ChoiceState::Loading;
            if self
                .controls
                .open_choice
                .as_ref()
                .is_some_and(|open| open.index == index)
            {
                self.controls.open_choice = None;
            }
        }
        cx.notify();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { source.resolve(&list, &values).await },
            move |this, outcome, cx| this.apply_option_list(index, ticket, outcome, cx),
            cx,
        );
    }

    fn apply_option_list(
        &mut self,
        index: usize,
        ticket: u64,
        outcome: CollectionOutcome<Vec<OptionEntry>>,
        cx: &mut Context<Self>,
    ) {
        let Some(FieldControl::Choice(choice)) = self
            .controls
            .fields
            .get_mut(index)
            .map(|field| &mut field.control)
        else {
            return;
        };
        let Some(binding) = &choice.option_list else {
            return;
        };
        if binding.ticket != ticket {
            return;
        }
        let previous = choice.selected.clone();
        let open_picker = self
            .controls
            .open_choice
            .as_ref()
            .filter(|open| open.index == index)
            .map(|open| open.picker.clone());
        match outcome {
            Ok(entries) => {
                choice.selected =
                    option_preselect(&entries, previous.as_ref(), binding.default.as_ref());
                let items: Vec<PickerItem> = entries.iter().map(option_item).collect();
                if let Some(picker) = open_picker {
                    if items.is_empty() {
                        self.controls.open_choice = None;
                    } else {
                        let refreshed = items.clone();
                        picker.update(cx, |picker, cx| picker.set_items(refreshed, cx));
                    }
                }
                choice.state = ChoiceState::Ready(items);
            }
            Err(failure) => {
                choice.selected = None;
                choice.state = ChoiceState::Failed(option_failure_message(&failure));
                if open_picker.is_some() {
                    self.controls.open_choice = None;
                }
            }
        }
        let selection_changed = self
            .controls
            .fields
            .get(index)
            .is_some_and(|field| field.selected_choice() != previous.as_ref());
        cx.notify();
        if selection_changed {
            self.resolve_dependents(index, cx);
        }
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.controls.focus_first(window, cx);
    }

    fn on_field_event(&mut self, index: usize, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Cancelled => self.cancel(cx),
            InputEvent::Changed(_) => {
                self.controls.entry_changed(index, cx);
                cx.notify();
                self.resolve_dependents_debounced(index, cx);
            }
            InputEvent::Submitted(_) | InputEvent::Blurred(_) => {}
        }
    }

    fn retry_option_list(&mut self, index: usize, cx: &mut Context<Self>) {
        self.resolve_option_list(index, ResolveMode::Load, cx);
    }

    fn toggle_field(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.controls.toggle(index) {
            cx.notify();
            self.resolve_dependents(index, cx);
        }
    }

    fn open_choice(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.controls
            .open_choice_picker(index, Self::on_choice_picker, window, cx);
        cx.notify();
    }

    fn on_choice_picker(&mut self, index: usize, event: &PickerEvent, cx: &mut Context<Self>) {
        match event {
            PickerEvent::Selected(id) => {
                let changed = self.controls.pick(index, id);
                cx.notify();
                if changed {
                    self.resolve_dependents(index, cx);
                }
            }
            PickerEvent::Cancelled => self.close_choice(cx),
        }
    }

    fn close_choice(&mut self, cx: &mut Context<Self>) {
        self.controls.open_choice = None;
        cx.notify();
    }

    fn awaits_debounced_resolve(&self, choice: &ChoiceControl) -> bool {
        choice.option_list.as_ref().is_some_and(|binding| {
            self.pending_text_changes.iter().any(|&changed| {
                self.controls
                    .fields
                    .get(changed)
                    .is_some_and(|field| binding.depends_on.contains(&field.key))
            })
        })
    }

    fn can_run(&self, cx: &Context<Self>) -> bool {
        self.controls.fields.iter().all(|field| {
            !field.awaiting_current
                && match &field.control {
                    FieldControl::Choice(choice) => {
                        matches!(choice.state, ChoiceState::Ready(_))
                            && choice.selected.is_some()
                            && !self.awaits_debounced_resolve(choice)
                    }
                    _ => !field.entry_invalid(cx),
                }
        })
    }

    fn current_values(&self, cx: &Context<Self>) -> BTreeMap<String, QuickActionFieldValue> {
        self.controls
            .fields
            .iter()
            .map(|field| (field.key.clone(), modal_value(field, cx)))
            .collect()
    }

    fn build_step(&self, cx: &Context<Self>) -> SubActionStep {
        self.action.merge_config(&self.current_values(cx))
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        if !self.can_run(cx) {
            return;
        }
        if let Some(field) = self.action.first_mismatched_field(&self.current_values(cx)) {
            tracing::warn!(field = %field.key, "quick action field value disagrees with its kind");
            return;
        }
        let step = self.build_step(cx);
        cx.emit(QuickActionModalEvent::Run {
            step,
            label: self.label.clone(),
        });
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(QuickActionModalEvent::Cancel);
    }
}

impl QuickActionModal {
    fn modal_body(&self, palette: &ForgePalette, density: Density, cx: &mut Context<Self>) -> Div {
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(scaled(BODY_GAP, density));
        if self.controls.fields.is_empty() {
            body = body.child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_ROW)
                    .text_color(palette.text_muted)
                    .child(tr!(
                        "integration_qa_modal_confirm_body",
                        label = self.label.clone()
                    )),
            );
        } else {
            let handlers = QuickFieldHandlers {
                toggle: Self::toggle_field,
                open: Self::open_choice,
                close: Self::close_choice,
                retry: Some(Self::retry_option_list),
            };
            for index in 0..self.controls.fields.len() {
                body = body.child(
                    self.controls
                        .render_field(index, FIELD_IDS, &handlers, palette, cx),
                );
            }
        }
        body
    }

    fn modal_footer(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Div {
        let hint = if self.destructive {
            tr!("integration_qa_modal_footer_destructive")
        } else {
            tr!("integration_qa_modal_footer_immediate")
        };
        let run_button = if self.destructive {
            destructive_button_with_icon(
                Icon::AlertTriangle,
                tr!("integration_qa_modal_confirm"),
                palette,
            )
        } else {
            primary_button_with_icon(
                Icon::PlayerPlayFilled,
                tr!("integration_qa_modal_run"),
                palette,
            )
        }
        .disabled(!self.can_run(cx))
        .on_click(
            "qa-modal-run",
            cx.listener(|this, _: &ClickEvent, _, cx| this.run(cx)),
        );
        let cancel_button = secondary_button(tr!("common_cancel"), palette).on_click(
            "qa-modal-cancel",
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
        );
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(scaled(BODY_GAP, density))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_META)
                    .text_color(palette.text_faint)
                    .child(hint),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(scaled(CHOICE_GAP, density))
                    .child(cancel_button)
                    .child(run_button),
            )
    }
}

impl Render for QuickActionModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();

        let body = self.modal_body(&palette, density, cx);
        let footer = self.modal_footer(&palette, density, cx);

        let card = modal(self.label.clone(), body, &palette)
            .header_icon(self.glyph, self.accent)
            .subtitle(tr!("integration_qa_modal_subtitle"))
            .width(MODAL_W)
            .footer(footer)
            .on_close(
                "qa-modal-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            );

        let modal_view = cx.entity();
        let modal_overlay = overlay(card, &palette)
            .on_dismiss("qa-modal-scrim", move |_window, cx| {
                modal_view.update(cx, |this, cx| this.cancel(cx));
            })
            .into_any_element();

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(modal_overlay)
    }
}

fn modal_value(field: &QuickField, cx: &App) -> QuickActionFieldValue {
    field
        .current_value(cx)
        .unwrap_or_else(|| QuickActionFieldValue::Text(String::new()))
}

fn option_item(entry: &OptionEntry) -> PickerItem {
    PickerItem {
        id: entry.value.clone().into(),
        label: entry.label.clone().into(),
        sublabel: entry
            .hint
            .as_ref()
            .map(|hint| option_hint_text(hint).into()),
        icon: entry
            .icon
            .as_ref()
            .map(|icon| Icon::from_name(icon.as_str())),
    }
}

fn option_preselect(
    entries: &[OptionEntry],
    previous: Option<&SharedString>,
    default: Option<&SharedString>,
) -> Option<SharedString> {
    let listed = |id: &&SharedString| entries.iter().any(|entry| entry.value == id.as_ref());
    if let Some(previous) = previous.filter(listed) {
        return Some(previous.clone());
    }
    let mut current = entries.iter().filter(|entry| entry.current);
    if let (Some(only), None) = (current.next(), current.next()) {
        return Some(only.value.clone().into());
    }
    default.filter(listed).cloned()
}
