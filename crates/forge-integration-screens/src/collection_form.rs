use forge_components::design_rems;
use gpui::Rems;
use std::collections::BTreeMap;

use forge_components::{ActivePresentation, InputEvent, PickerEvent, tr};
use forge_platform_core::{
    CollectionField, CollectionFieldAccess, CollectionItem, CollectionItemId, QuickActionField,
    QuickActionFieldValue,
};
use gpui::{App, Context, EventEmitter, Window, div, prelude::*};

use forge_ui_base::user_text_string;

use crate::quick_action_controls::{
    OptionListSupport, QuickFieldControls, QuickFieldHandlers, QuickFieldIds, QuickFieldSeed,
};

const FORM_GAP: Rems = design_rems(12.0);
const FIELD_IDS: QuickFieldIds = QuickFieldIds {
    toggle: "collection-form-toggle",
    choice: "collection-form-choice",
    retry: "collection-form-retry",
    reveal: "collection-form-reveal",
    copy: "collection-form-copy",
};

pub(crate) enum CollectionFormEvent {
    Cancelled,
}

pub(crate) struct CollectionForm {
    editing: Option<CollectionItemId>,
    editing_title: Option<String>,
    controls: QuickFieldControls,
    submitting: bool,
    running_operation: Option<String>,
}

impl EventEmitter<CollectionFormEvent> for CollectionForm {}

impl CollectionForm {
    pub(crate) fn new(
        schema: &[CollectionField],
        item: Option<&CollectionItem>,
        cx: &mut Context<Self>,
    ) -> Self {
        let editing = item.is_some();
        let specs: Vec<QuickActionField> = schema
            .iter()
            .map(|declared| entry_spec(declared, editing))
            .collect();
        let seeds = schema
            .iter()
            .zip(&specs)
            .map(|(declared, spec)| QuickFieldSeed {
                spec,
                initial: item
                    .and_then(|item| item.values.get(&declared.field.key))
                    .or(declared.field.default.as_ref()),
                max_chars: declared.max_chars,
                secret: declared.secret.is_some(),
                locked: locked_reason(declared, editing),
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
            running_operation: None,
        }
    }

    pub(crate) fn running_operation(&self) -> Option<&str> {
        self.running_operation.as_deref()
    }

    pub(crate) fn set_running_operation(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        self.running_operation = key;
        cx.notify();
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.submitting || self.running_operation.is_some()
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
        !self.is_busy()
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

    fn toggle_reveal(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.controls.toggle_reveal(index, cx) {
            cx.notify();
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
            reveal: Some(Self::toggle_reveal),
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

fn entry_spec(declared: &CollectionField, editing: bool) -> QuickActionField {
    let keeps_stored = declared
        .secret
        .is_some_and(|secret| secret.blank_keeps_stored);
    QuickActionField {
        required: declared.field.required && !(editing && keeps_stored),
        ..declared.field.clone()
    }
}

fn locked_reason(declared: &CollectionField, editing: bool) -> Option<String> {
    match &declared.access {
        CollectionFieldAccess::FixedAfterCreate { reason } if editing => {
            Some(user_text_string(reason))
        }
        CollectionFieldAccess::FixedAfterCreate { .. } | CollectionFieldAccess::Editable => None,
    }
}

#[cfg(test)]
mod tests {
    use forge_platform_core::{
        CollectionItemAccess, QuickActionField, QuickActionFieldKind, SecretReveal, SetupSecret,
    };
    use gpui::{Entity, TestAppContext};
    use rstest::rstest;

    use super::*;
    use crate::quick_action_controls::FieldControl;
    use crate::test_support::{in_test_app, install_presentation};

    const TITLE: &str = "title";
    const COST: &str = "cost";
    const INPUT: &str = "needs_input";
    const NAME: &str = "name";
    const URL: &str = "url";
    const TITLE_LIMIT: usize = 45;
    const NAME_FIXED: &str = "Rename by creating new binding";

    fn field(key: &str, kind: QuickActionFieldKind, required: bool) -> QuickActionField {
        QuickActionField {
            key: key.to_owned(),
            label: forge_types::VerbatimText::new(key).into(),
            kind,
            default: None,
            placeholder: None,
            hint: None,
            required,
            reads_current: false,
        }
    }

    fn editable(field: QuickActionField, max_chars: Option<usize>) -> CollectionField {
        CollectionField {
            field,
            max_chars,
            secret: None,
            access: CollectionFieldAccess::Editable,
        }
    }

    fn reward_schema() -> Vec<CollectionField> {
        vec![
            editable(
                field(TITLE, QuickActionFieldKind::Text, true),
                Some(TITLE_LIMIT),
            ),
            editable(
                field(
                    COST,
                    QuickActionFieldKind::Int {
                        min: 1,
                        max: i64::MAX,
                    },
                    true,
                ),
                None,
            ),
            editable(field(INPUT, QuickActionFieldKind::Toggle, false), None),
        ]
    }

    fn webhook_schema(blank_keeps_stored: bool) -> Vec<CollectionField> {
        vec![
            CollectionField {
                access: CollectionFieldAccess::FixedAfterCreate {
                    reason: forge_types::VerbatimText::new(NAME_FIXED).into(),
                },
                ..editable(field(NAME, QuickActionFieldKind::Text, true), None)
            },
            CollectionField {
                secret: Some(SetupSecret {
                    reveal: SecretReveal::StoredValue,
                    blank_keeps_stored,
                }),
                ..editable(field(URL, QuickActionFieldKind::Text, true), None)
            },
        ]
    }

    fn existing_reward() -> CollectionItem {
        CollectionItem {
            id: CollectionItemId::new("rw1"),
            title: "Hydrate".to_owned(),
            values: BTreeMap::from([
                (
                    TITLE.to_owned(),
                    QuickActionFieldValue::Text("Hydrate".to_owned()),
                ),
                (COST.to_owned(), QuickActionFieldValue::Int(250)),
                (INPUT.to_owned(), QuickActionFieldValue::Toggle(true)),
            ]),
            toggles: BTreeMap::new(),
            access: CollectionItemAccess::Manageable,
        }
    }

    fn existing_webhook(name: &str) -> CollectionItem {
        CollectionItem {
            id: CollectionItemId::new("alerts"),
            title: "alerts".to_owned(),
            values: BTreeMap::from([
                (
                    NAME.to_owned(),
                    QuickActionFieldValue::Text(name.to_owned()),
                ),
                (
                    URL.to_owned(),
                    QuickActionFieldValue::Text("https://example.test/hook".to_owned()),
                ),
            ]),
            toggles: BTreeMap::new(),
            access: CollectionItemAccess::Manageable,
        }
    }

    fn open_over(
        cx: &mut TestAppContext,
        schema: &[CollectionField],
        item: Option<CollectionItem>,
    ) -> Entity<CollectionForm> {
        install_presentation(cx);
        cx.update(|cx| cx.new(|cx| CollectionForm::new(schema, item.as_ref(), cx)))
    }

    fn open(cx: &mut TestAppContext, item: Option<CollectionItem>) -> Entity<CollectionForm> {
        open_over(cx, &reward_schema(), item)
    }

    fn type_into(cx: &mut TestAppContext, form: &Entity<CollectionForm>, index: usize, text: &str) {
        cx.update(|cx| {
            let input = match &form.read(cx).controls.fields[index].control {
                FieldControl::Text(input) => input.clone(),
                _ => unreachable!("the typed field is a text field"),
            };
            input.update(cx, |input, cx| input.set_content(text.to_owned(), cx));
        });
    }

    fn can_submit(cx: &mut TestAppContext, form: &Entity<CollectionForm>) -> bool {
        cx.update(|cx| form.read(cx).can_submit(cx))
    }

    mod editing {
        use super::*;

        #[gpui::test]
        fn prefills_every_declared_value(cx: &mut TestAppContext) {
            let form = open(cx, Some(existing_reward()));

            let values = cx.update(|cx| form.read(cx).values(cx));

            assert_eq!(values, existing_reward().values);
        }

        #[gpui::test]
        fn server_error_lands_on_declared_field(cx: &mut TestAppContext) {
            let form = open(cx, Some(existing_reward()));

            let shown = cx.update(|cx| {
                form.update(cx, |form, cx| {
                    form.show_field_error(TITLE, "taken".to_owned(), cx)
                })
            });

            assert!(shown);
        }

        #[gpui::test]
        fn server_error_for_undeclared_field_is_refused(cx: &mut TestAppContext) {
            let form = open(cx, Some(existing_reward()));

            let shown = cx.update(|cx| {
                form.update(cx, |form, cx| {
                    form.show_field_error("in_stock", "nope".to_owned(), cx)
                })
            });

            assert!(!shown);
        }
    }

    mod submit_gate {
        use super::*;

        #[rstest]
        #[case::ascii_at_limit("a".repeat(TITLE_LIMIT), true)]
        #[case::cyrillic_at_limit("ї".repeat(TITLE_LIMIT), true)]
        #[case::one_over_limit("a".repeat(TITLE_LIMIT + 1), false)]
        fn title_limit_counts_characters(#[case] title: String, #[case] accepted: bool) {
            in_test_app(move |cx| {
                let form = open(cx, Some(existing_reward()));

                type_into(cx, &form, 0, &title);

                assert_eq!(can_submit(cx, &form), accepted);
            });
        }

        #[gpui::test]
        fn blank_required_title_blocks_submit(cx: &mut TestAppContext) {
            let form = open(cx, Some(existing_reward()));

            type_into(cx, &form, 0, "   ");

            assert!(!can_submit(cx, &form));
        }

        #[gpui::test]
        fn new_form_blocks_without_required_title(cx: &mut TestAppContext) {
            let form = open(cx, None);

            assert!(!can_submit(cx, &form));
        }

        #[gpui::test]
        fn new_form_accepts_once_required_title_is_typed(cx: &mut TestAppContext) {
            let form = open(cx, None);

            type_into(cx, &form, 0, "Hydrate");

            assert!(can_submit(cx, &form));
        }

        #[gpui::test]
        fn submitting_blocks_second_submit(cx: &mut TestAppContext) {
            let form = open(cx, Some(existing_reward()));

            cx.update(|cx| form.update(cx, |form, cx| form.set_submitting(true, cx)));

            assert!(!can_submit(cx, &form));
        }

        #[gpui::test]
        fn running_operation_blocks_submit(cx: &mut TestAppContext) {
            let form = open(cx, Some(existing_reward()));

            cx.update(|cx| {
                form.update(cx, |form, cx| {
                    form.set_running_operation(Some("test_post".to_owned()), cx)
                })
            });

            assert!(!can_submit(cx, &form));
        }
    }

    mod fixed_after_create {
        use super::*;

        #[gpui::test]
        fn locked_value_does_not_block_submit(cx: &mut TestAppContext) {
            let form = open_over(cx, &webhook_schema(false), Some(existing_webhook("")));

            assert!(can_submit(cx, &form));
        }

        #[gpui::test]
        fn blank_value_blocks_submit_when_creating(cx: &mut TestAppContext) {
            let form = open_over(cx, &webhook_schema(false), None);

            type_into(cx, &form, 1, "https://example.test/hook");

            assert!(!can_submit(cx, &form));
        }
    }

    mod secret {
        use super::*;

        #[rstest]
        #[case::editing_keeps_stored(true, true, true)]
        #[case::editing_needs_value(true, false, false)]
        #[case::creating_keeps_stored(false, true, false)]
        fn blank_secret_submits_only_when_editing_keeps_stored(
            #[case] editing: bool,
            #[case] blank_keeps_stored: bool,
            #[case] accepted: bool,
        ) {
            in_test_app(move |cx| {
                let item = editing.then(|| existing_webhook("alerts"));
                let form = open_over(cx, &webhook_schema(blank_keeps_stored), item);

                type_into(cx, &form, 0, "alerts");
                type_into(cx, &form, 1, "");

                assert_eq!(can_submit(cx, &form), accepted);
            });
        }
    }

    mod labels {
        use super::*;

        #[gpui::test]
        fn resolve_declared_codes_in_installed_language(cx: &mut TestAppContext) {
            crate::test_support::install_language(forge_storage::Language::Uk);
            let code = |name| forge_types::MessageCode::from_static("twitch", name);
            let schema = vec![
                editable(
                    QuickActionField {
                        label: code("label_title").into(),
                        ..field(TITLE, QuickActionFieldKind::Text, true)
                    },
                    None,
                ),
                editable(
                    QuickActionField {
                        label: code("label_require_viewer_input").into(),
                        ..field(INPUT, QuickActionFieldKind::Toggle, false)
                    },
                    None,
                ),
            ];
            let form = open_over(cx, &schema, None);

            let labels = cx.update(|cx| {
                form.read(cx)
                    .controls
                    .fields
                    .iter()
                    .map(|field| field.label.clone())
                    .collect::<Vec<_>>()
            });

            assert_eq!(labels, ["Назва", "Вимагати введення від глядача"]);
        }
    }
}
