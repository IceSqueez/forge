use super::*;
use forge_components::{
    CodeEditor, VariableEntry, VariableGroup, VariablePicker, VariablePickerEvent,
    VariablePickerLabels, dropdown, ghost_button_with_icon,
};
use forge_form_kit::variable_groups;
use forge_form_kit::{ConfigField, InputFlavor};
use forge_registry::ScopedVariable;
use time::OffsetDateTime;

#[derive(Clone)]
pub(super) enum InsertTarget {
    Input(Entity<TextInput>),
    Area(Entity<TextArea>),
    Code(Entity<CodeEditor>),
}

#[derive(Clone, Copy, PartialEq)]
enum InsertMode {
    AtCaret,
    AtCaretUnformatted,
    WholeValue,
}

impl InsertMode {
    fn offers_formats(self) -> bool {
        self == Self::AtCaret
    }
}

impl InsertTarget {
    fn insert(&self, text: &str, mode: InsertMode, cx: &mut App) {
        match self {
            Self::Input(input) => input.update(cx, |input, cx| {
                if mode == InsertMode::WholeValue {
                    input.clear(cx);
                }
                input.insert_at_caret(text, cx);
            }),
            Self::Area(area) => area.update(cx, |area, cx| {
                if mode == InsertMode::WholeValue {
                    area.clear(cx);
                }
                area.insert_at_caret(text, cx);
            }),
            Self::Code(editor) => editor.update(cx, |editor, cx| {
                if mode == InsertMode::WholeValue {
                    editor.clear(cx);
                }
                editor.insert_at_caret(text, cx);
            }),
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Input(input) => input.update(cx, |input, cx| input.focus(window, cx)),
            Self::Area(area) => area.update(cx, |area, cx| area.focus(window, cx)),
            Self::Code(editor) => editor.update(cx, |editor, cx| editor.focus(window, cx)),
        }
    }
}

struct OpenVariablePicker {
    key: String,
    target: InsertTarget,
    mode: InsertMode,
    picker: Entity<VariablePicker>,
    _sub: Subscription,
}

#[derive(Default)]
pub(super) struct VariableInsert {
    scope: Vec<ScopedVariable>,
    open: Option<OpenVariablePicker>,
}

impl EditSubActionForm {
    #[must_use]
    pub(in crate::actions_screen) fn with_variable_scope(
        mut self,
        scope: Vec<ScopedVariable>,
    ) -> Self {
        self.variables.scope = scope;
        self
    }

    fn open_variable_picker(
        &mut self,
        key: String,
        target: InsertTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_open = self
            .variables
            .open
            .as_ref()
            .is_some_and(|open| open.key == key);
        if already_open {
            self.close_variable_picker(window, cx);
            return;
        }
        self.select_picker = None;
        self.datetime_picker = None;
        let mode = self.insert_mode_for(&key);
        let palette = cx.palette();
        let groups = variable_groups(
            &self.variables.scope,
            forge_ui_base::active_names_language(cx),
            OffsetDateTime::now_utc(),
            &palette,
        );
        let groups = if mode.offers_formats() {
            groups
        } else {
            without_formats(groups)
        };
        let labels = VariablePickerLabels {
            placeholder: tr!("actions_var_picker_search").into(),
            empty: tr!("actions_var_picker_empty").into(),
            no_format: tr!("actions_var_picker_no_format").into(),
        };
        let picker = cx.new(|cx| VariablePicker::new(labels, groups, window, cx));
        let sub = cx.subscribe_in(&picker, window, Self::on_variable_picker_event);
        picker.update(cx, |picker, cx| picker.focus(window, cx));
        self.variables.open = Some(OpenVariablePicker {
            key,
            target,
            mode,
            picker,
            _sub: sub,
        });
        cx.notify();
    }

    fn insert_mode_for(&self, key: &str) -> InsertMode {
        let field = self.fields.iter().find(|field| match field {
            ConfigField::Input { key: k, .. } | ConfigField::Code { key: k, .. } => k == key,
            _ => false,
        });
        match field {
            Some(ConfigField::Input {
                flavor: InputFlavor::DateTime,
                ..
            }) => InsertMode::WholeValue,
            Some(ConfigField::Code { .. }) => InsertMode::AtCaretUnformatted,
            _ => InsertMode::AtCaret,
        }
    }

    fn on_variable_picker_event(
        &mut self,
        _picker: &Entity<VariablePicker>,
        event: &VariablePickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            VariablePickerEvent::Picked(token) => self.insert_variable(token, window, cx),
            VariablePickerEvent::Cancelled => self.close_variable_picker(window, cx),
        }
    }

    fn insert_variable(&mut self, token: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.variables.open.take() {
            open.target.insert(token, open.mode, cx);
            open.target.focus(window, cx);
        }
        cx.notify();
    }

    fn close_variable_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.variables.open.take() {
            open.target.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn dismiss_variable_picker(&mut self, cx: &mut Context<Self>) {
        self.variables.open = None;
        cx.notify();
    }

    pub(super) fn variable_button(
        &self,
        key: &str,
        target: InsertTarget,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key_open = key.to_owned();
        ghost_button_with_icon(Icon::Variable, tr!("actions_var_picker_open"), palette)
            .ink(palette.warning)
            .on_click(
                SharedString::from(format!("actions-sub-variable-{key}")),
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.open_variable_picker(key_open.clone(), target.clone(), window, cx)
                }),
            )
            .into_any_element()
    }

    pub(super) fn with_variable_popover(
        &self,
        key: &str,
        field: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let popover = self
            .variables
            .open
            .as_ref()
            .filter(|open| open.key == key)
            .map(|open| {
                let view = cx.entity();
                dropdown(open.picker.clone()).on_dismiss(move |_window, cx| {
                    view.update(cx, |this, cx| this.dismiss_variable_picker(cx));
                })
            });
        div()
            .relative()
            .w_full()
            .child(field)
            .children(popover)
            .into_any_element()
    }
}

fn without_formats(groups: Vec<VariableGroup>) -> Vec<VariableGroup> {
    groups
        .into_iter()
        .map(|group| VariableGroup {
            entries: group
                .entries
                .into_iter()
                .map(|entry| VariableEntry {
                    formats: Vec::new(),
                    ..entry
                })
                .collect(),
            ..group
        })
        .collect()
}
