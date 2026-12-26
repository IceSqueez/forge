use forge_components::design_rems;
use gpui::Rems;
use std::collections::BTreeMap;

use forge_components::{ActivePresentation, InputEvent, PickerEvent, tr};
use forge_platform_core::{
    CollectionField, CollectionItem, CollectionItemId, QuickActionFieldValue,
};
use gpui::{App, Context, EventEmitter, Window, div, prelude::*};

use crate::quick_action_controls::{
    OptionListSupport, QuickFieldControls, QuickFieldHandlers, QuickFieldIds, QuickFieldSeed,
};

const FORM_GAP: Rems = design_rems(12.0);
const FIELD_IDS: QuickFieldIds = QuickFieldIds {
    toggle: "collection-form-toggle",
    choice: "collection-form-choice",
    retry: "collection-form-retry",
};

pub(crate) enum CollectionFormEvent {
    Cancelled,
}

pub(crate) struct CollectionForm {
    editing: Option<CollectionItemId>,
    editing_title: Option<String>,
    controls: QuickFieldControls,
    submitting: bool,
}

impl EventEmitter<CollectionFormEvent> for CollectionForm {}

impl CollectionForm {
    pub(crate) fn new(
        schema: &[CollectionField],
        item: Option<&CollectionItem>,
        cx: &mut Context<Self>,
    ) -> Self {
        let seeds = schema
            .iter()
            .map(|declared| QuickFieldSeed {
                spec: &declared.field,
                initial: item
                    .and_then(|item| item.values.get(&declared.field.key))
                    .or(declared.field.default.as_ref()),
                max_chars: declared.max_chars,
            })
            .collect();
        let lists = OptionListSupport {
            declared: &[],
            unavailable: tr!("collection_field_unsupported"),
        };
        Self {
            editing: item.map(|item| item.id.clone()),
            editing_title: item.map(|item| item.title.clone()),
            controls: QuickFieldControls::new(seeds, &lists, Self::on_field_event, cx),
            submitting: false,
        }
    }

    pub(crate) fn editing(&self) -> Option<&CollectionItemId> {
        self.editing.as_ref()
    }

    pub(crate) fn editing_title(&self) -> Option<&str> {
        self.editing_title.as_deref()
    }

    pub(crate) fn is_submitting(&self) -> bool {
        self.submitting
    }

    pub(crate) fn set_submitting(&mut self, submitting: bool, cx: &mut Context<Self>) {
        self.submitting = submitting;
        cx.notify();
    }

    pub(crate) fn show_field_error(
        &mut self,
        key: &str,
        message: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let fields = &mut self.controls.fields;
        let Some(index) = fields.iter().position(|field| field.key == key) else {
            return false;
        };
        if let Some(field) = fields.get_mut(index) {
            field.error = Some(message);
        }
        self.controls.revalidate(index, cx);
        cx.notify();
        true
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.controls.focus_first(window, cx);
    }

    pub(crate) fn can_submit(&self, cx: &App) -> bool {
        !self.submitting
            && self
                .controls
                .fields
                .iter()
                .all(|field| !field.entry_invalid(cx))
    }

    pub(crate) fn values(&self, cx: &App) -> BTreeMap<String, QuickActionFieldValue> {
        self.controls.values(cx)
    }

    fn on_field_event(&mut self, index: usize, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Cancelled => cx.emit(CollectionFormEvent::Cancelled),
            InputEvent::Changed(_) => {
                self.controls.entry_changed(index, cx);
                cx.notify();
            }
            InputEvent::Submitted(_) | InputEvent::Blurred(_) => {}
        }
    }

    fn toggle_field(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.controls.toggle(index) {
            cx.notify();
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
                self.controls.pick(index, id);
                cx.notify();
            }
            PickerEvent::Cancelled => self.close_choice(cx),
        }
    }

    fn close_choice(&mut self, cx: &mut Context<Self>) {
        self.controls.open_choice = None;
        cx.notify();
    }
}

impl Render for CollectionForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let handlers = QuickFieldHandlers {
            toggle: Self::toggle_field,
            open: Self::open_choice,
            close: Self::close_choice,
            retry: None,
        };
        let mut body = div().w_full().flex().flex_col().gap(FORM_GAP);
        for index in 0..self.controls.fields.len() {
            body = body.child(
                self.controls
                    .render_field(index, FIELD_IDS, &handlers, &palette, cx),
            );
        }
        body
    }
}
