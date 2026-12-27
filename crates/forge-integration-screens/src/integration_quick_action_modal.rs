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
    reveal: "qa-reveal",
    copy: "qa-copy",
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
                secret: false,
                locked: None,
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
                reveal: None,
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use forge_components::{Density, Presentation, ThemeId};
    use forge_components::{Picker, PickerLabels};
    use forge_platform_core::{
        CollectionFailure, CollectionRevisionSignal, CollectionRevisions, OptionHint, OptionListId,
        OptionListMetadata, QuickActionAccent, QuickActionChoiceSource, QuickActionField,
        QuickActionFieldKind, QuickActionLiveness, SectionIcon,
    };
    use forge_storage::Language;
    use forge_types::Variant;
    use gpui::{Entity, TestAppContext};
    use tokio::sync::oneshot;

    use super::*;
    use crate::quick_action_controls::OpenChoice;
    use crate::test_support::{in_test_app, runtime};
    use crate::test_support::{install_language, message_in};
    use rstest::rstest;

    type Resolved = CollectionOutcome<Vec<OptionEntry>>;
    type ResolveCall = (String, BTreeMap<String, QuickActionFieldValue>);
    type HeldResolve = Option<(String, oneshot::Sender<Resolved>)>;

    struct FakeOptionSource {
        lists: Vec<OptionListMetadata>,
        entries: Mutex<BTreeMap<String, Resolved>>,
        held: bool,
        pending: Mutex<Vec<HeldResolve>>,
        calls: Mutex<Vec<ResolveCall>>,
        signal: CollectionRevisionSignal,
    }

    impl FakeOptionSource {
        fn new(lists: Vec<OptionListMetadata>, held: bool) -> Arc<Self> {
            Arc::new(Self {
                lists,
                entries: Mutex::new(BTreeMap::new()),
                held,
                pending: Mutex::new(Vec::new()),
                calls: Mutex::new(Vec::new()),
                signal: CollectionRevisionSignal::new(),
            })
        }

        fn answering(lists: Vec<OptionListMetadata>, answers: Vec<(&str, Resolved)>) -> Arc<Self> {
            let fake = Self::new(lists, false);
            for (list, answer) in answers {
                fake.answer(list, answer);
            }
            fake
        }

        fn answer(&self, list: &str, answer: Resolved) {
            self.entries.lock().unwrap().insert(list.to_owned(), answer);
        }

        fn release(&self, position: usize, answer: Resolved) {
            let (_, sender) = self.pending.lock().unwrap()[position].take().unwrap();
            sender.send(answer).unwrap();
        }

        fn release_latest(&self, list: &str, answer: Resolved) {
            let position = self
                .pending
                .lock()
                .unwrap()
                .iter()
                .rposition(|slot| slot.as_ref().is_some_and(|(name, _)| name == list))
                .unwrap();
            self.release(position, answer);
        }

        fn take_calls(&self) -> Vec<ResolveCall> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }
    }

    #[async_trait::async_trait]
    impl BuiltinOptionSource for FakeOptionSource {
        fn option_lists(&self) -> Vec<OptionListMetadata> {
            self.lists.clone()
        }

        fn revisions(&self) -> CollectionRevisions {
            self.signal.subscribe()
        }

        async fn resolve(
            &self,
            list: &OptionListId,
            depends_on_values: &BTreeMap<String, QuickActionFieldValue>,
        ) -> Resolved {
            self.calls
                .lock()
                .unwrap()
                .push((list.to_string(), depends_on_values.clone()));
            if !self.held {
                return self
                    .entries
                    .lock()
                    .unwrap()
                    .get(list.as_str())
                    .cloned()
                    .unwrap_or(Ok(Vec::new()));
            }
            let (sender, receiver) = oneshot::channel();
            self.pending
                .lock()
                .unwrap()
                .push(Some((list.to_string(), sender)));
            receiver.await.unwrap_or(Err(CollectionFailure::Transport))
        }
    }

    #[derive(Debug, PartialEq)]
    enum Seen {
        Loading,
        Ready(Vec<String>),
        Failed(String),
    }

    struct Harness {
        modal: Entity<QuickActionModal>,
        rt: tokio::runtime::Runtime,
        paused_clock: bool,
    }

    impl Harness {
        fn open(
            cx: &mut TestAppContext,
            source: Option<Arc<FakeOptionSource>>,
            fields: Vec<QuickActionField>,
        ) -> Self {
            install_language(Language::Uk);
            cx.update(|cx| {
                cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            });
            let rt = runtime();
            let handle = rt.handle().clone();
            let source = source.map(|fake| fake as Arc<dyn BuiltinOptionSource>);
            let modal = cx.update(|cx| {
                cx.new(|cx| QuickActionModal::new(option_action(fields), source, handle, cx))
            });
            let harness = Self {
                modal,
                rt,
                paused_clock: false,
            };
            harness.settle(cx);
            harness
        }

        fn reading(
            cx: &mut TestAppContext,
            source: Option<Arc<FakeOptionSource>>,
            reader: Option<Arc<FakeCurrentValues>>,
            fields: Vec<QuickActionField>,
        ) -> Self {
            install_language(Language::Uk);
            cx.update(|cx| {
                cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            });
            let rt = crate::test_support::paused_runtime();
            let handle = rt.handle().clone();
            let source = source.map(|fake| fake as Arc<dyn BuiltinOptionSource>);
            let reader = reader.map(|fake| fake as Arc<dyn BuiltinCurrentValues>);
            let modal = cx.update(|cx| {
                cx.new(|cx| {
                    QuickActionModal::new(option_action(fields), source, handle, cx)
                        .with_current_values(reader, cx)
                })
            });
            let harness = Self {
                modal,
                rt,
                paused_clock: true,
            };
            harness.settle(cx);
            harness
        }

        fn settle(&self, cx: &mut TestAppContext) {
            if self.paused_clock {
                crate::test_support::settle_paused_runtime_work(cx, &self.rt);
            } else {
                crate::test_support::settle_runtime_work(cx, &self.rt);
            }
        }

        fn advance_runtime_clock(&self, cx: &mut TestAppContext, duration: Duration) {
            self.rt.block_on(tokio::time::advance(duration));
            self.settle(cx);
        }

        fn awaiting(&self, cx: &mut TestAppContext) -> Vec<bool> {
            self.modal.read_with(cx, |modal, _| {
                modal
                    .controls
                    .fields
                    .iter()
                    .map(|field| field.awaiting_current)
                    .collect()
            })
        }

        fn entry_text(&self, cx: &mut TestAppContext, index: usize) -> String {
            self.modal.read_with(cx, |modal, cx| {
                match &modal.controls.fields[index].control {
                    FieldControl::Text(input) | FieldControl::Int { input, .. } => {
                        input.read(cx).content().to_owned()
                    }
                    _ => panic!("field {index} is not a single-line entry"),
                }
            })
        }

        fn seen(&self, cx: &mut TestAppContext, index: usize) -> Seen {
            self.modal
                .read_with(cx, |modal, _| match &modal.controls.fields[index].control {
                    FieldControl::Choice(choice) => match &choice.state {
                        ChoiceState::Loading => Seen::Loading,
                        ChoiceState::Ready(items) => {
                            Seen::Ready(items.iter().map(|item| item.label.to_string()).collect())
                        }
                        ChoiceState::Failed(text) => Seen::Failed(text.clone()),
                    },
                    _ => panic!("field {index} is not a choice"),
                })
        }

        fn selected(&self, cx: &mut TestAppContext, index: usize) -> Option<String> {
            self.modal.read_with(cx, |modal, _| {
                modal.controls.fields[index]
                    .selected_choice()
                    .map(|selected| selected.to_string())
            })
        }

        fn can_run(&self, cx: &mut TestAppContext) -> bool {
            self.modal.update(cx, |modal, cx| modal.can_run(cx))
        }

        fn awaits_parent(&self, cx: &mut TestAppContext, index: usize) -> bool {
            self.modal
                .read_with(cx, |modal, _| match &modal.controls.fields[index].control {
                    FieldControl::Choice(choice) => modal.controls.awaits_parent_choice(choice),
                    _ => panic!("field {index} is not a choice"),
                })
        }

        fn pick(&self, cx: &mut TestAppContext, index: usize, value: &str) {
            let event = PickerEvent::Selected(SharedString::from(value.to_owned()));
            self.modal
                .update(cx, |modal, cx| modal.on_choice_picker(index, &event, cx));
            self.settle(cx);
        }

        fn retry(&self, cx: &mut TestAppContext, index: usize) {
            self.modal
                .update(cx, |modal, cx| modal.retry_option_list(index, cx));
            self.settle(cx);
        }

        fn type_text(&self, cx: &mut TestAppContext, index: usize, text: &str) {
            let input =
                self.modal
                    .read_with(cx, |modal, _| match &modal.controls.fields[index].control {
                        FieldControl::Text(input) => input.clone(),
                        _ => panic!("field {index} is not a text input"),
                    });
            input.update(cx, |input, cx| input.insert_at_caret(text, cx));
            self.settle(cx);
        }

        fn toggle(&self, cx: &mut TestAppContext, index: usize) {
            self.modal
                .update(cx, |modal, cx| modal.toggle_field(index, cx));
            self.settle(cx);
        }

        fn step_config(&self, cx: &mut TestAppContext, key: &str) -> Option<Variant> {
            self.modal.update(cx, |modal, cx| {
                modal.build_step(cx).config.get(key).cloned()
            })
        }

        fn wait(&self, cx: &mut TestAppContext, duration: Duration) {
            cx.executor().advance_clock(duration);
            self.settle(cx);
        }
    }

    fn text_field(key: &str) -> QuickActionField {
        QuickActionField {
            key: key.to_owned(),
            label: forge_types::VerbatimText::new(key).into(),
            kind: QuickActionFieldKind::Text,
            default: None,
            placeholder: None,
            hint: None,
            required: false,
            reads_current: false,
        }
    }

    fn toggle_field(key: &str) -> QuickActionField {
        QuickActionField {
            kind: QuickActionFieldKind::Toggle,
            ..text_field(key)
        }
    }

    fn text_call(list: &str, key: &str, value: &str) -> ResolveCall {
        (
            list.to_owned(),
            BTreeMap::from([(
                key.to_owned(),
                QuickActionFieldValue::Text(value.to_owned()),
            )]),
        )
    }

    fn option_action(fields: Vec<QuickActionField>) -> QuickAction {
        QuickAction {
            label: forge_types::VerbatimText::new("Switch scene").into(),
            icon: SectionIcon::new("arrows-shuffle"),
            enabled: true,
            locked_reason: None,
            liveness: QuickActionLiveness::Unknown,
            group: None,
            destructive: false,
            accent: QuickActionAccent::Brand,
            subaction_template: SubActionStep {
                kind_id: "obs.scene.switch_current".to_owned(),
                config: BTreeMap::from([("scene".to_owned(), Variant::String(String::new()))]),
                enabled: true,
                continue_on_error: false,
                condition: None,
                label: None,
            },
            fields,
            collection: None,
        }
    }

    fn option_field(key: &str, list: &str, default: Option<&str>) -> QuickActionField {
        QuickActionField {
            key: key.to_owned(),
            label: forge_types::VerbatimText::new(key).into(),
            kind: QuickActionFieldKind::Choice(QuickActionChoiceSource::OptionList(
                OptionListId::new(list),
            )),
            default: default.map(|value| QuickActionFieldValue::Text(value.to_owned())),
            placeholder: None,
            hint: None,
            required: true,
            reads_current: false,
        }
    }

    fn list(id: &str) -> OptionListMetadata {
        OptionListMetadata::new(OptionListId::new(id))
    }

    fn entry(value: &str) -> OptionEntry {
        OptionEntry::new(value, value)
    }

    const ONE_CURRENT: &[(&str, bool)] = &[("Main", false), ("BRB", true), ("Ending", false)];
    const NO_CURRENT: &[(&str, bool)] = &[("Main", false), ("BRB", false)];
    const TWO_CURRENT: &[(&str, bool)] = &[("Main", true), ("BRB", true)];

    fn values_of(selected: Option<SharedString>) -> Option<String> {
        selected.map(|value| value.to_string())
    }

    type ReadValues = BTreeMap<String, QuickActionFieldValue>;

    #[derive(Default)]
    struct FakeCurrentValues {
        reads: Mutex<Vec<Vec<String>>>,
        pending: Mutex<Vec<oneshot::Sender<ReadValues>>>,
    }

    impl FakeCurrentValues {
        fn held() -> Arc<Self> {
            Arc::new(Self::default())
        }

        fn answer(&self, values: Vec<(&str, QuickActionFieldValue)>) {
            let sender = self.pending.lock().unwrap().pop().unwrap();
            sender
                .send(
                    values
                        .into_iter()
                        .map(|(key, value)| (key.to_owned(), value))
                        .collect(),
                )
                .unwrap();
        }

        fn reads(&self) -> Vec<Vec<String>> {
            self.reads.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl BuiltinCurrentValues for FakeCurrentValues {
        async fn read_current(&self, field_keys: &[String]) -> ReadValues {
            self.reads.lock().unwrap().push(field_keys.to_vec());
            let (sender, receiver) = oneshot::channel();
            self.pending.lock().unwrap().push(sender);
            receiver.await.unwrap_or_default()
        }
    }

    fn reads_current(field: QuickActionField) -> QuickActionField {
        QuickActionField {
            reads_current: true,
            ..field
        }
    }

    fn text(value: &str) -> QuickActionFieldValue {
        QuickActionFieldValue::Text(value.to_owned())
    }

    fn defaulted_text_field(key: &str, default: &str) -> QuickActionField {
        QuickActionField {
            default: Some(text(default)),
            ..text_field(key)
        }
    }

    fn int_field(key: &str, min: i64, max: i64, default: i64) -> QuickActionField {
        QuickActionField {
            kind: QuickActionFieldKind::Int { min, max },
            default: Some(QuickActionFieldValue::Int(default)),
            ..text_field(key)
        }
    }

    fn static_choice_field(key: &str, options: &[&str], default: &str) -> QuickActionField {
        QuickActionField {
            kind: QuickActionFieldKind::Choice(QuickActionChoiceSource::Static(
                options
                    .iter()
                    .map(|value| forge_platform_core::QuickActionChoiceOption {
                        value: (*value).to_owned(),
                        label: forge_types::VerbatimText::new(*value).into(),
                    })
                    .collect(),
            )),
            default: Some(text(default)),
            required: true,
            ..text_field(key)
        }
    }

    mod option_preselect {
        use super::*;

        #[rstest]
        #[case::kept_selection_over_current(
            ONE_CURRENT,
            Some("Ending"),
            Some("Main"),
            Some("Ending")
        )]
        #[case::vanished_selection_falls_to_current(
            ONE_CURRENT,
            Some("Gone"),
            Some("Main"),
            Some("BRB")
        )]
        #[case::single_current_without_default(ONE_CURRENT, None, None, Some("BRB"))]
        #[case::listed_default_without_current(
            NO_CURRENT,
            Some("Gone"),
            Some("Main"),
            Some("Main")
        )]
        #[case::unlisted_default(NO_CURRENT, None, Some("Gone"), None)]
        #[case::nothing_to_prefer(NO_CURRENT, None, None, None)]
        #[case::two_current_without_default(TWO_CURRENT, None, None, None)]
        #[case::two_current_with_default(TWO_CURRENT, None, Some("Main"), Some("Main"))]
        #[case::empty_list(&[], Some("Main"), Some("Main"), None)]
        fn prefers_kept_selection_then_single_current_then_listed_default(
            #[case] entries: &[(&str, bool)],
            #[case] previous: Option<&str>,
            #[case] default: Option<&str>,
            #[case] expected: Option<&str>,
        ) {
            let entries: Vec<OptionEntry> = entries
                .iter()
                .map(|(value, current)| {
                    if *current {
                        entry(value).as_current()
                    } else {
                        entry(value)
                    }
                })
                .collect();
            let previous = previous.map(SharedString::from);
            let default = default.map(SharedString::from);

            assert_eq!(
                values_of(option_preselect(
                    &entries,
                    previous.as_ref(),
                    default.as_ref()
                )),
                expected.map(str::to_owned)
            );
        }
    }

    mod option_item {
        use super::*;

        #[test]
        fn keeps_label_verbatim_and_translates_only_hint() {
            install_language(Language::Uk);
            let entry = OptionEntry::new("scene-1", "option_hint_live")
                .with_hint(OptionHint::new("option_hint_current_scene").arg("scene", "Main"));

            let item = option_item(&entry);

            assert_eq!(
                (
                    item.id.to_string(),
                    item.label.to_string(),
                    item.sublabel
                        .map(|hint| hint.replace(crate::test_support::FORMAT_ISOLATES, "")),
                ),
                (
                    "scene-1".to_owned(),
                    "option_hint_live".to_owned(),
                    Some("Зараз: Main (В ЕФІРІ)".to_owned()),
                )
            );
        }
    }

    mod option_lists {
        use super::*;

        #[gpui::test]
        fn run_enables_once_preselected_list_arrives(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(vec![list("scenes")], true);
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![option_field("scene", "scenes", Some("Main"))],
            );
            let while_loading = harness.can_run(cx);

            fake.release(0, Ok(vec![entry("Main"), entry("BRB")]));
            harness.settle(cx);

            assert_eq!((while_loading, harness.can_run(cx)), (false, true));
        }

        #[gpui::test]
        fn run_stays_disabled_when_ready_list_has_nothing_to_preselect(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("scenes")],
                vec![("scenes", Ok(vec![entry("Main"), entry("BRB")]))],
            );
            let harness = Harness::open(
                cx,
                Some(fake),
                vec![option_field("scene", "scenes", Some("Gone"))],
            );

            assert_eq!(
                (harness.seen(cx, 0), harness.can_run(cx)),
                (
                    Seen::Ready(vec!["Main".to_owned(), "BRB".to_owned()]),
                    false
                )
            );
        }

        #[gpui::test]
        fn empty_list_without_parent_blocks_run(cx: &mut TestAppContext) {
            let fake =
                FakeOptionSource::answering(vec![list("polls")], vec![("polls", Ok(Vec::new()))]);
            let harness = Harness::open(cx, Some(fake), vec![option_field("poll", "polls", None)]);

            assert_eq!(
                (
                    harness.seen(cx, 0),
                    harness.awaits_parent(cx, 0),
                    harness.can_run(cx)
                ),
                (Seen::Ready(Vec::new()), false, false)
            );
        }

        #[gpui::test]
        fn dependent_list_awaits_unset_parent(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("rewards"), list("redemptions").depending_on("reward")],
                vec![("rewards", Ok(vec![entry("Hydrate"), entry("Stretch")]))],
            );
            let harness = Harness::open(
                cx,
                Some(fake),
                vec![
                    option_field("reward", "rewards", None),
                    option_field("redemption", "redemptions", None),
                ],
            );

            assert_eq!(
                (
                    harness.seen(cx, 1),
                    harness.awaits_parent(cx, 1),
                    harness.can_run(cx)
                ),
                (Seen::Ready(Vec::new()), true, false)
            );
        }

        #[gpui::test]
        fn choosing_parent_leaves_empty_dependent_list_blocking_run(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("rewards"), list("redemptions").depending_on("reward")],
                vec![("rewards", Ok(vec![entry("Hydrate"), entry("Stretch")]))],
            );
            let harness = Harness::open(
                cx,
                Some(fake),
                vec![
                    option_field("reward", "rewards", None),
                    option_field("redemption", "redemptions", None),
                ],
            );

            harness.pick(cx, 0, "Hydrate");

            assert_eq!(
                (
                    harness.seen(cx, 1),
                    harness.awaits_parent(cx, 1),
                    harness.can_run(cx)
                ),
                (Seen::Ready(Vec::new()), false, false)
            );
        }

        #[gpui::test]
        fn blank_text_parent_never_holds_list_back(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("sources").depending_on("filter")],
                vec![("sources", Ok(Vec::new()))],
            );
            let harness = Harness::open(
                cx,
                Some(fake),
                vec![
                    text_field("filter"),
                    option_field("source", "sources", None),
                ],
            );

            assert!(!harness.awaits_parent(cx, 1));
        }

        #[gpui::test]
        fn emptied_list_closes_open_picker(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("redemptions")],
                vec![("redemptions", Ok(vec![entry("Nova"), entry("Mira")]))],
            );
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![option_field("redemption", "redemptions", None)],
            );
            harness.modal.update(cx, |modal, cx| {
                let labels = PickerLabels {
                    placeholder: "".into(),
                    empty: "".into(),
                };
                let picker = cx.new(|cx| Picker::new(labels, Vec::new(), cx));
                let sub = cx.subscribe(&picker, |_, _, _: &PickerEvent, _| {});
                modal.controls.open_choice = Some(OpenChoice {
                    index: 0,
                    picker,
                    _sub: sub,
                });
            });
            fake.answer("redemptions", Ok(Vec::new()));

            fake.signal.bump();
            harness.settle(cx);

            assert!(
                harness
                    .modal
                    .read_with(cx, |modal, _| modal.controls.open_choice.is_none())
            );
        }

        #[gpui::test]
        fn run_disabled_while_dependent_list_reloads_with_kept_selection(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(
                vec![list("scenes"), list("sources").depending_on("scene")],
                true,
            );
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![
                    option_field("scene", "scenes", None),
                    option_field("source", "sources", None),
                ],
            );
            fake.release_latest("scenes", Ok(vec![entry("Main").as_current(), entry("BRB")]));
            harness.settle(cx);
            fake.release_latest("sources", Ok(vec![entry("Camera").as_current()]));
            harness.settle(cx);
            let before_change = harness.can_run(cx);

            harness.pick(cx, 0, "BRB");

            assert_eq!(
                (
                    before_change,
                    harness.seen(cx, 1),
                    harness.selected(cx, 1),
                    harness.can_run(cx)
                ),
                (true, Seen::Loading, Some("Camera".to_owned()), false)
            );
        }

        #[rstest]
        #[case::other_list_declared(Some(vec![list("scenes")]))]
        #[case::no_option_source(None)]
        fn undeclared_list_renders_unavailable(#[case] declared: Option<Vec<OptionListMetadata>>) {
            in_test_app(move |cx| {
                let source = declared.map(|lists| FakeOptionSource::new(lists, false));
                let harness =
                    Harness::open(cx, source, vec![option_field("source", "sources", None)]);

                assert_eq!(
                    harness.seen(cx, 0),
                    Seen::Failed(message_in(Language::Uk, "integration_qa_field_unavailable"))
                );
            });
        }

        #[gpui::test]
        fn undeclared_list_is_never_resolved(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(vec![list("scenes")], false);
            Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![option_field("source", "sources", None)],
            );

            assert!(fake.take_calls().is_empty());
        }

        #[gpui::test]
        fn failed_resolve_blocks_run_with_failure_text(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("scenes")],
                vec![("scenes", Err(CollectionFailure::RateLimited))],
            );
            let harness = Harness::open(
                cx,
                Some(fake),
                vec![option_field("scene", "scenes", Some("Main"))],
            );

            assert_eq!(
                (harness.seen(cx, 0), harness.can_run(cx)),
                (
                    Seen::Failed(message_in(
                        Language::Uk,
                        "integration_qa_options_rate_limited"
                    )),
                    false
                )
            );
        }

        #[gpui::test]
        fn superseded_resolve_result_is_dropped(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(vec![list("scenes")], true);
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![option_field("scene", "scenes", None)],
            );
            harness.retry(cx, 0);

            fake.release(1, Ok(vec![entry("Fresh")]));
            harness.settle(cx);
            fake.release(0, Ok(vec![entry("Stale")]));
            harness.settle(cx);

            assert_eq!(harness.seen(cx, 0), Seen::Ready(vec!["Fresh".to_owned()]));
        }
    }

    mod dependency_resolve {
        use super::*;

        #[gpui::test]
        fn changed_dependency_re_resolves_only_dependent_list(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![
                    list("scenes"),
                    list("sources").depending_on("scene"),
                    list("devices"),
                ],
                vec![
                    ("scenes", Ok(vec![entry("Main").as_current(), entry("BRB")])),
                    ("sources", Ok(vec![entry("Camera")])),
                    ("devices", Ok(vec![entry("Mic")])),
                ],
            );
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![
                    option_field("scene", "scenes", None),
                    option_field("source", "sources", None),
                    option_field("device", "devices", None),
                ],
            );
            fake.take_calls();

            harness.pick(cx, 0, "BRB");

            assert_eq!(
                fake.take_calls(),
                vec![(
                    "sources".to_owned(),
                    BTreeMap::from([(
                        "scene".to_owned(),
                        QuickActionFieldValue::Text("BRB".to_owned())
                    )]),
                )]
            );
        }

        #[gpui::test]
        fn picking_selected_value_skips_re_resolve(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("scenes"), list("sources").depending_on("scene")],
                vec![("scenes", Ok(vec![entry("Main").as_current()]))],
            );
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![
                    option_field("scene", "scenes", None),
                    option_field("source", "sources", None),
                ],
            );
            fake.take_calls();

            harness.pick(cx, 0, "Main");

            assert!(fake.take_calls().is_empty());
        }

        #[gpui::test]
        fn text_burst_re_resolves_once_after_quiet_period(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(vec![list("channels").depending_on("query")], false);
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![
                    text_field("query"),
                    option_field("channel", "channels", None),
                ],
            );
            fake.take_calls();
            let gap = TEXT_DEPENDENCY_DEBOUNCE / 2;
            let just_short = TEXT_DEPENDENCY_DEBOUNCE - Duration::from_millis(1);

            for key in ["a", "b", "c"] {
                harness.type_text(cx, 0, key);
                harness.wait(cx, gap);
            }
            harness.wait(cx, just_short - gap);
            let inside_the_window = fake.take_calls();
            harness.wait(cx, Duration::from_millis(1));
            let after_the_window = fake.take_calls();
            harness.wait(cx, TEXT_DEPENDENCY_DEBOUNCE * 4);

            assert_eq!(
                (inside_the_window, after_the_window, fake.take_calls()),
                (
                    Vec::new(),
                    vec![text_call("channels", "query", "abc")],
                    Vec::new()
                )
            );
        }

        #[gpui::test]
        fn run_disabled_from_text_edit_until_re_resolved_list_lands(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(vec![list("channels").depending_on("query")], true);
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![
                    text_field("query"),
                    option_field("channel", "channels", None),
                ],
            );
            fake.release_latest("channels", Ok(vec![entry("Lobby").as_current()]));
            harness.settle(cx);
            let before_typing = harness.can_run(cx);

            harness.type_text(cx, 0, "forge");
            let right_after_typing = harness.can_run(cx);
            harness.wait(cx, TEXT_DEPENDENCY_DEBOUNCE - Duration::from_millis(1));
            let inside_the_window = harness.can_run(cx);
            harness.wait(cx, Duration::from_millis(1));
            let while_reloading = (harness.seen(cx, 1), harness.can_run(cx));
            fake.release_latest("channels", Ok(vec![entry("Forge").as_current()]));
            harness.settle(cx);

            assert_eq!(
                (
                    before_typing,
                    right_after_typing,
                    inside_the_window,
                    while_reloading,
                    harness.can_run(cx)
                ),
                (true, false, false, (Seen::Loading, false), true)
            );
        }

        #[gpui::test]
        fn two_text_dependencies_in_one_window_re_resolve_each_once(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(
                vec![
                    list("channels").depending_on("query"),
                    list("games").depending_on("genre"),
                ],
                false,
            );
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![
                    text_field("query"),
                    text_field("genre"),
                    option_field("channel", "channels", None),
                    option_field("game", "games", None),
                ],
            );
            fake.take_calls();

            harness.type_text(cx, 0, "forge");
            harness.type_text(cx, 1, "rpg");
            harness.type_text(cx, 0, "!");
            harness.wait(cx, TEXT_DEPENDENCY_DEBOUNCE);
            let mut calls = fake.take_calls();
            calls.sort_by(|left, right| left.0.cmp(&right.0));

            assert_eq!(
                calls,
                vec![
                    text_call("channels", "query", "forge!"),
                    text_call("games", "genre", "rpg"),
                ]
            );
        }

        #[gpui::test]
        fn toggle_dependency_re_resolves_at_once(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(vec![list("rewards").depending_on("paused")], false);
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![
                    toggle_field("paused"),
                    option_field("reward", "rewards", None),
                ],
            );
            fake.take_calls();

            harness.toggle(cx, 0);

            assert_eq!(
                fake.take_calls(),
                vec![(
                    "rewards".to_owned(),
                    BTreeMap::from([("paused".to_owned(), QuickActionFieldValue::Toggle(true))]),
                )]
            );
        }

        #[gpui::test]
        fn choice_pick_during_text_wait_re_resolves_at_once(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![
                    list("scenes"),
                    list("sources").depending_on("scene"),
                    list("channels").depending_on("query"),
                ],
                vec![("scenes", Ok(vec![entry("Main").as_current(), entry("BRB")]))],
            );
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![
                    text_field("query"),
                    option_field("scene", "scenes", None),
                    option_field("source", "sources", None),
                    option_field("channel", "channels", None),
                ],
            );
            harness.type_text(cx, 0, "forge");
            fake.take_calls();

            harness.pick(cx, 1, "BRB");

            assert_eq!(
                fake.take_calls(),
                vec![text_call("sources", "scene", "BRB")]
            );
        }
    }

    mod revision {
        use super::*;

        #[gpui::test]
        fn bump_re_resolves_open_modal_with_new_entries(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("scenes")],
                vec![("scenes", Ok(vec![entry("Main")]))],
            );
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![option_field("scene", "scenes", None)],
            );
            fake.answer("scenes", Ok(vec![entry("Main"), entry("Live")]));

            fake.signal.bump();
            harness.settle(cx);

            assert_eq!(
                harness.seen(cx, 0),
                Seen::Ready(vec!["Main".to_owned(), "Live".to_owned()])
            );
        }

        #[gpui::test]
        fn refresh_keeps_ready_list_and_selection_until_result_lands(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::new(vec![list("scenes")], true);
            let harness = Harness::open(
                cx,
                Some(Arc::clone(&fake)),
                vec![option_field("scene", "scenes", None)],
            );
            fake.release(0, Ok(vec![entry("Main").as_current()]));
            harness.settle(cx);

            fake.signal.bump();
            harness.settle(cx);

            assert_eq!(
                (
                    harness.seen(cx, 0),
                    harness.selected(cx, 0),
                    harness.can_run(cx),
                    fake.take_calls().len()
                ),
                (
                    Seen::Ready(vec!["Main".to_owned()]),
                    Some("Main".to_owned()),
                    true,
                    2
                )
            );
        }
    }

    mod step_config {
        use super::*;

        #[gpui::test]
        fn merges_picked_option_under_field_key(cx: &mut TestAppContext) {
            let fake = FakeOptionSource::answering(
                vec![list("scenes")],
                vec![(
                    "scenes",
                    Ok(vec![entry("Main").as_current(), entry("Gameplay")]),
                )],
            );
            let harness =
                Harness::open(cx, Some(fake), vec![option_field("scene", "scenes", None)]);

            harness.pick(cx, 0, "Gameplay");

            assert_eq!(
                harness.step_config(cx, "scene"),
                Some(Variant::String("Gameplay".to_owned()))
            );
        }
    }

    mod current_values {
        use super::*;

        #[gpui::test]
        fn opening_reads_once_with_readable_keys_only(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![
                    reads_current(text_field("title")),
                    toggle_field("notify"),
                    reads_current(text_field("category")),
                ],
            );

            assert_eq!(
                reader.reads(),
                vec![vec!["title".to_owned(), "category".to_owned()]]
            );
        }

        #[gpui::test]
        fn reader_not_asked_without_readable_fields(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![text_field("title"), toggle_field("notify")],
            );

            assert_eq!(
                (reader.reads(), harness.can_run(cx)),
                (Vec::<Vec<String>>::new(), true)
            );
        }

        #[gpui::test]
        fn readable_fields_without_reader_never_hold_run(cx: &mut TestAppContext) {
            let harness =
                Harness::reading(cx, None, None, vec![reads_current(text_field("title"))]);

            assert_eq!(
                (harness.awaiting(cx), harness.can_run(cx)),
                (vec![false], true)
            );
        }

        #[gpui::test]
        fn run_enables_once_read_lands(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![reads_current(text_field("title"))],
            );
            let while_reading = harness.can_run(cx);

            reader.answer(vec![("title", text("Live now"))]);
            harness.settle(cx);

            assert_eq!((while_reading, harness.can_run(cx)), (false, true));
        }

        #[gpui::test]
        fn empty_answer_keeps_static_default(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![reads_current(defaulted_text_field("title", "Default"))],
            );

            reader.answer(Vec::new());
            harness.settle(cx);

            assert_eq!(
                (harness.can_run(cx), harness.entry_text(cx, 0)),
                (true, "Default".to_owned())
            );
        }

        #[gpui::test]
        fn unanswered_read_releases_run_at_deadline(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![reads_current(defaulted_text_field("title", "Default"))],
            );
            let margin = Duration::from_millis(5);

            harness.advance_runtime_clock(cx, CURRENT_VALUE_READ_DEADLINE - margin);
            let just_before = harness.can_run(cx);
            harness.advance_runtime_clock(cx, margin * 2);

            assert_eq!(
                (just_before, harness.can_run(cx), harness.entry_text(cx, 0)),
                (false, true, "Default".to_owned())
            );
        }

        #[gpui::test]
        fn untouched_fields_take_read_value(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![
                    reads_current(defaulted_text_field("title", "Old title")),
                    reads_current(toggle_field("mature")),
                    reads_current(int_field("delay", 0, 10, 3)),
                ],
            );

            reader.answer(vec![
                ("title", text("Current title")),
                ("mature", QuickActionFieldValue::Toggle(true)),
                ("delay", QuickActionFieldValue::Int(7)),
            ]);
            harness.settle(cx);

            assert_eq!(
                (
                    harness.step_config(cx, "title"),
                    harness.step_config(cx, "mature"),
                    harness.step_config(cx, "delay"),
                ),
                (
                    Some(Variant::String("Current title".to_owned())),
                    Some(Variant::Bool(true)),
                    Some(Variant::Int(7)),
                )
            );
        }

        #[gpui::test]
        fn user_changed_fields_keep_user_value(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![
                    reads_current(text_field("title")),
                    reads_current(toggle_field("mature")),
                    reads_current(static_choice_field(
                        "privacy",
                        &["public", "unlisted", "private"],
                        "public",
                    )),
                ],
            );
            harness.type_text(cx, 0, "Mine");
            harness.toggle(cx, 1);
            harness.toggle(cx, 1);
            harness.pick(cx, 2, "private");

            reader.answer(vec![
                ("title", text("Theirs")),
                ("mature", QuickActionFieldValue::Toggle(true)),
                ("privacy", text("unlisted")),
            ]);
            harness.settle(cx);

            assert_eq!(
                (
                    harness.step_config(cx, "title"),
                    harness.step_config(cx, "mature"),
                    harness.step_config(cx, "privacy"),
                ),
                (
                    Some(Variant::String("Mine".to_owned())),
                    Some(Variant::Bool(false)),
                    Some(Variant::String("private".to_owned())),
                )
            );
        }

        #[gpui::test]
        fn unaccepted_read_value_is_dropped(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![reads_current(int_field("delay", 0, 10, 3))],
            );

            reader.answer(vec![("delay", QuickActionFieldValue::Int(11))]);
            harness.settle(cx);

            assert_eq!(
                (harness.entry_text(cx, 0), harness.can_run(cx)),
                ("3".to_owned(), true)
            );
        }

        #[gpui::test]
        fn static_choice_selects_read_value(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![reads_current(static_choice_field(
                    "privacy",
                    &["public", "unlisted", "private"],
                    "public",
                ))],
            );

            reader.answer(vec![("privacy", text("unlisted"))]);
            harness.settle(cx);

            assert_eq!(harness.selected(cx, 0), Some("unlisted".to_owned()));
        }

        #[gpui::test]
        fn list_choice_preselects_read_value_once_list_loads(cx: &mut TestAppContext) {
            let lists = FakeOptionSource::new(vec![list("categories")], true);
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                Some(Arc::clone(&lists)),
                Some(Arc::clone(&reader)),
                vec![reads_current(option_field(
                    "category",
                    "categories",
                    Some("20"),
                ))],
            );

            reader.answer(vec![("category", text("22"))]);
            harness.settle(cx);
            lists.release(0, Ok(vec![entry("20"), entry("22"), entry("24")]));
            harness.settle(cx);

            assert_eq!(harness.selected(cx, 0), Some("22".to_owned()));
        }

        #[gpui::test]
        fn read_value_re_resolves_dependent_lists(cx: &mut TestAppContext) {
            let lists = FakeOptionSource::new(vec![list("titles").depending_on("game")], false);
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                Some(Arc::clone(&lists)),
                Some(Arc::clone(&reader)),
                vec![
                    reads_current(text_field("game")),
                    option_field("title", "titles", None),
                ],
            );
            lists.take_calls();

            reader.answer(vec![("game", text("Chess"))]);
            harness.settle(cx);

            assert_eq!(
                lists.take_calls(),
                vec![text_call("titles", "game", "Chess")]
            );
        }

        #[gpui::test]
        fn answer_clears_every_awaiting_flag(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let harness = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![
                    reads_current(text_field("title")),
                    reads_current(text_field("tags")),
                    reads_current(int_field("delay", 0, 10, 3)),
                ],
            );
            let while_reading = harness.awaiting(cx);
            harness.type_text(cx, 0, "Mine");

            reader.answer(vec![("delay", QuickActionFieldValue::Int(99))]);
            harness.settle(cx);

            assert_eq!(
                (while_reading, harness.awaiting(cx)),
                (vec![true, true, true], vec![false, false, false])
            );
        }

        #[gpui::test]
        fn late_answer_after_drop_is_discarded(cx: &mut TestAppContext) {
            let reader = FakeCurrentValues::held();
            let Harness { modal, rt, .. } = Harness::reading(
                cx,
                None,
                Some(Arc::clone(&reader)),
                vec![reads_current(text_field("title"))],
            );
            let released = modal.downgrade();
            drop(modal);
            cx.run_until_parked();
            let released_while_reading = released.upgrade().is_none();

            reader.answer(vec![("title", text("Late"))]);
            crate::test_support::settle_until_tasks_drain_to(cx, &rt, 0);

            assert_eq!(
                (released_while_reading, released.upgrade().is_none()),
                (true, true)
            );
        }
    }
}
