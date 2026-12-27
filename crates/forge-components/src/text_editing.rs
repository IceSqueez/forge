use std::borrow::Cow;
use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, Context, Div, EventEmitter, InteractiveElement, KeyBinding, MouseButton,
    MouseDownEvent, MouseUpEvent, Pixels, Point, Task, UTF16Selection, Window, actions, px,
};

pub(crate) use gpui::EntityInputHandler;

use crate::caret_blink::CaretHost;
use crate::text_buffer::{EditKind, TextBuffer};
use crate::text_drag::{DRAG_SCROLL_TICK, DragViewport, TextEdge};
use crate::text_edit::{offset_from_utf16, offset_to_utf16, range_from_utf16, range_to_utf16};
use crate::text_input::InputEvent;

const ROW_CENTER: f32 = 0.5;
const EDGE_INSET: Pixels = px(1.0);

pub(crate) const CARET_WIDTH: Pixels = px(1.5);
pub(crate) const SELECTION_ALPHA: f32 = 0.25;
pub(crate) const COMPOSITION_UNDERLINE: Pixels = px(1.0);
pub(crate) const LINE_HEIGHT_RATIO: f32 = 1.5;

actions!(
    forge_text_editing,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        InsertNewline,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
    ]
);

pub(crate) fn editing_key_bindings(context: &str) -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("backspace", Backspace, Some(context)),
        KeyBinding::new("delete", Delete, Some(context)),
        KeyBinding::new("left", Left, Some(context)),
        KeyBinding::new("right", Right, Some(context)),
        KeyBinding::new("up", Up, Some(context)),
        KeyBinding::new("down", Down, Some(context)),
        KeyBinding::new("shift-left", SelectLeft, Some(context)),
        KeyBinding::new("shift-right", SelectRight, Some(context)),
        KeyBinding::new("shift-up", SelectUp, Some(context)),
        KeyBinding::new("shift-down", SelectDown, Some(context)),
        KeyBinding::new("home", Home, Some(context)),
        KeyBinding::new("end", End, Some(context)),
        KeyBinding::new("enter", InsertNewline, Some(context)),
        KeyBinding::new("cmd-a", SelectAll, Some(context)),
        KeyBinding::new("ctrl-a", SelectAll, Some(context)),
        KeyBinding::new("cmd-c", Copy, Some(context)),
        KeyBinding::new("ctrl-c", Copy, Some(context)),
        KeyBinding::new("cmd-x", Cut, Some(context)),
        KeyBinding::new("ctrl-x", Cut, Some(context)),
        KeyBinding::new("cmd-v", Paste, Some(context)),
        KeyBinding::new("ctrl-v", Paste, Some(context)),
        KeyBinding::new("cmd-z", Undo, Some(context)),
        KeyBinding::new("ctrl-z", Undo, Some(context)),
        KeyBinding::new("cmd-shift-z", Redo, Some(context)),
        KeyBinding::new("ctrl-shift-z", Redo, Some(context)),
        KeyBinding::new("ctrl-y", Redo, Some(context)),
    ]
}

#[derive(Default)]
pub(crate) struct CaretMotion {
    pub(crate) drag_selecting: bool,
    pub(crate) goal_x: Option<Pixels>,
    pub(crate) drag_pointer: Option<Point<Pixels>>,
    pub(crate) drag_ticker: Option<Task<()>>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct EditPolicy {
    pub(crate) read_only: bool,
    pub(crate) single_line: bool,
    pub(crate) concealed: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct VerticalMove {
    pub(crate) below: bool,
    pub(crate) extend: bool,
}

pub(crate) struct Composition<'t> {
    pub(crate) replaced_utf16: Option<Range<usize>>,
    pub(crate) text: &'t str,
    pub(crate) selected_utf16_in_text: Option<Range<usize>>,
}

pub(crate) fn vertical_probe_y(
    caret_y: Pixels,
    line_height: Pixels,
    below: bool,
    content_height: Pixels,
) -> Pixels {
    let target = if below {
        caret_y + line_height + line_height * ROW_CENTER
    } else {
        caret_y - line_height * ROW_CENTER
    };
    let last = (content_height - EDGE_INSET).max(px(0.0));
    target.clamp(px(0.0), last)
}

pub(crate) trait TextEditor: CaretHost + EventEmitter<InputEvent> {
    fn buffer(&self) -> &TextBuffer;

    fn buffer_mut(&mut self) -> &mut TextBuffer;

    fn motion(&mut self) -> &mut CaretMotion;

    fn offset_for_position(&self, position: Point<Pixels>) -> usize;

    fn bounds_for_offsets(
        &self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>>;

    fn drag_viewport(&self) -> Option<DragViewport>;

    fn set_drag_scroll(&mut self, scroll: Pixels);

    fn policy(&self) -> EditPolicy {
        EditPolicy::default()
    }

    fn reveal_caret(&mut self) {}

    fn sync_after_edit(&mut self) {}

    fn offset_for_input_point(&self, point: Point<Pixels>) -> Option<usize> {
        Some(self.offset_for_position(point))
    }

    fn vertical_target(
        &mut self,
        _below: bool,
        _goal_x: Option<Pixels>,
        _window: &mut Window,
    ) -> Option<(Pixels, usize)> {
        None
    }

    fn cursor_offset(&self) -> usize {
        self.buffer().cursor()
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        offset_to_utf16(self.buffer().as_str(), offset)
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        offset_from_utf16(self.buffer().as_str(), offset)
    }

    fn caret_moved(&mut self, cx: &mut Context<Self>) {
        self.reveal_caret();
        self.caret().wake();
        cx.notify();
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        self.sync_after_edit();
        self.reveal_caret();
        self.caret().wake();
        cx.emit(InputEvent::Changed(self.buffer().text().into()));
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.buffer_mut().move_to(offset);
        self.caret_moved(cx);
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.buffer_mut().select_to(offset);
        self.caret_moved(cx);
    }

    fn navigate(&mut self, step: impl FnOnce(&mut TextBuffer), cx: &mut Context<Self>) {
        self.motion().goal_x = None;
        step(self.buffer_mut());
        self.caret_moved(cx);
    }

    fn edit(&mut self, change: impl FnOnce(&mut TextBuffer), cx: &mut Context<Self>) {
        if self.policy().read_only {
            return;
        }
        self.motion().goal_x = None;
        change(self.buffer_mut());
        self.edited(cx);
    }

    fn edit_if_changed(&mut self, change: fn(&mut TextBuffer) -> bool, cx: &mut Context<Self>) {
        if self.policy().read_only || !change(self.buffer_mut()) {
            return;
        }
        self.motion().goal_x = None;
        self.edited(cx);
    }

    fn admitted<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if self.policy().single_line {
            Cow::Owned(text.replace('\n', " "))
        } else {
            Cow::Borrowed(text)
        }
    }

    fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = self.admitted(text);
        self.edit(|buffer| buffer.insert(&text, EditKind::Standalone), cx);
    }

    fn move_vertical(&mut self, step: VerticalMove, window: &mut Window, cx: &mut Context<Self>) {
        let goal_x = self.motion().goal_x;
        let Some((goal_x, target)) = self.vertical_target(step.below, goal_x, window) else {
            return;
        };
        self.motion().goal_x = Some(goal_x);
        if step.extend {
            self.select_to(target, cx);
        } else {
            self.move_to(target, cx);
        }
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(TextBuffer::move_left, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(TextBuffer::move_right, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(TextBuffer::select_left, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(TextBuffer::select_right, cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(TextBuffer::select_all, cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        if self.policy().single_line {
            self.navigate(|buffer| buffer.move_to(0), cx);
        } else {
            self.navigate(TextBuffer::move_to_line_start, cx);
        }
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        if self.policy().single_line {
            self.navigate(|buffer| buffer.move_to(buffer.as_str().len()), cx);
        } else {
            self.navigate(TextBuffer::move_to_line_end, cx);
        }
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        let step = VerticalMove {
            below: false,
            extend: false,
        };
        self.move_vertical(step, window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        let step = VerticalMove {
            below: true,
            extend: false,
        };
        self.move_vertical(step, window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        let step = VerticalMove {
            below: false,
            extend: true,
        };
        self.move_vertical(step, window, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        let step = VerticalMove {
            below: true,
            extend: true,
        };
        self.move_vertical(step, window, cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_if_changed(TextBuffer::delete_backward, cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_if_changed(TextBuffer::delete_forward, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.policy().concealed {
            return;
        }
        if let Some(text) = self.buffer().selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        let policy = self.policy();
        if policy.read_only {
            return;
        }
        let Some(text) = self.buffer().selected_text() else {
            return;
        };
        if !policy.concealed {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        }
        self.edit(|buffer| buffer.insert("", EditKind::Standalone), cx);
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_if_changed(TextBuffer::undo, cx);
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_if_changed(TextBuffer::redo, cx);
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let offset = self.offset_for_position(event.position);
        let motion = self.motion();
        motion.drag_selecting = true;
        motion.goal_x = None;
        if event.modifiers.shift {
            self.select_to(offset, cx);
        } else {
            self.move_to(offset, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.end_drag(cx);
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let motion = self.motion();
        motion.drag_selecting = false;
        motion.drag_pointer = None;
        motion.drag_ticker = None;
        cx.notify();
    }

    fn drag_pointer_moved(
        &mut self,
        position: Point<Pixels>,
        pressed: Option<MouseButton>,
        cx: &mut Context<Self>,
    ) {
        if !self.motion().drag_selecting {
            return;
        }
        if pressed != Some(MouseButton::Left) {
            self.end_drag(cx);
            return;
        }
        self.motion().drag_pointer = Some(position);
        self.extend_drag(px(0.0), cx);
        self.arm_drag_scroll(cx);
    }

    fn drag_scroll_step(&mut self) -> Pixels {
        let pointer = self.motion().drag_pointer;
        pointer
            .zip(self.drag_viewport())
            .map_or(px(0.0), |(pointer, viewport)| viewport.scroll_step(pointer))
    }

    fn extend_drag(&mut self, step: Pixels, cx: &mut Context<Self>) {
        let pointer = self.motion().drag_pointer;
        let (Some(pointer), Some(mut viewport)) = (pointer, self.drag_viewport()) else {
            return;
        };
        viewport.scroll = (viewport.scroll + step)
            .max(px(0.0))
            .min(viewport.max_scroll);
        self.set_drag_scroll(viewport.scroll);
        let target = match viewport.document_edge_past(pointer) {
            Some(TextEdge::Start) => 0,
            Some(TextEdge::End) => self.buffer().as_str().len(),
            None => self.offset_for_position(viewport.pinned(pointer)),
        };
        self.buffer_mut().select_to(target);
        self.caret().wake();
        cx.notify();
    }

    fn arm_drag_scroll(&mut self, cx: &mut Context<Self>) {
        if self.motion().drag_ticker.is_some() || self.drag_scroll_step() == px(0.0) {
            return;
        }
        let ticker = cx.spawn(async move |editor, cx| {
            loop {
                cx.background_executor().timer(DRAG_SCROLL_TICK).await;
                let scrolling = editor.update(cx, |editor, cx| editor.tick_drag_scroll(cx));
                if !matches!(scrolling, Ok(true)) {
                    break;
                }
            }
        });
        self.motion().drag_ticker = Some(ticker);
    }

    fn tick_drag_scroll(&mut self, cx: &mut Context<Self>) -> bool {
        let step = self.drag_scroll_step();
        if step == px(0.0) {
            self.motion().drag_ticker = None;
            return false;
        }
        self.extend_drag(step, cx);
        true
    }

    fn input_text_for_range(
        &self,
        range_utf16: &Range<usize>,
        actual_range: &mut Option<Range<usize>>,
    ) -> Option<String> {
        if self.policy().concealed {
            return None;
        }
        let content = self.buffer().as_str();
        let range = range_from_utf16(content, range_utf16);
        actual_range.replace(range_to_utf16(content, &range));
        content.get(range).map(str::to_string)
    }

    fn input_selection(&self) -> UTF16Selection {
        let buffer = self.buffer();
        UTF16Selection {
            range: range_to_utf16(buffer.as_str(), buffer.selected_range()),
            reversed: buffer.is_reversed(),
        }
    }

    fn input_marked_range(&self) -> Option<Range<usize>> {
        let buffer = self.buffer();
        buffer
            .marked_range()
            .map(|range| range_to_utf16(buffer.as_str(), range))
    }

    fn input_unmark(&mut self) {
        self.buffer_mut().unmark();
    }

    fn input_replace(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if self.policy().read_only {
            return;
        }
        self.buffer_mut().replace_in_utf16_range(range_utf16, text);
        self.edited(cx);
    }

    fn input_compose(&mut self, composition: Composition<'_>, cx: &mut Context<Self>) {
        let policy = self.policy();
        if policy.read_only || policy.concealed {
            return;
        }
        self.buffer_mut().replace_and_mark_in_utf16_range(
            composition.replaced_utf16,
            composition.text,
            composition.selected_utf16_in_text,
        );
        self.edited(cx);
    }

    fn input_bounds_for_range(
        &self,
        range_utf16: &Range<usize>,
        element_bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let range =
            self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end);
        self.bounds_for_offsets(range, element_bounds)
    }

    fn input_index_for_point(&self, point: Point<Pixels>) -> Option<usize> {
        self.offset_for_input_point(point)
            .map(|offset| self.offset_to_utf16(offset))
    }
}

pub(crate) fn with_editing_actions<T: TextEditor>(field: Div, cx: &mut Context<T>) -> Div {
    field
        .on_action(cx.listener(T::backspace))
        .on_action(cx.listener(T::delete))
        .on_action(cx.listener(T::left))
        .on_action(cx.listener(T::right))
        .on_action(cx.listener(T::select_left))
        .on_action(cx.listener(T::select_right))
        .on_action(cx.listener(T::select_all))
        .on_action(cx.listener(T::home))
        .on_action(cx.listener(T::end))
        .on_action(cx.listener(T::copy))
        .on_action(cx.listener(T::cut))
        .on_mouse_down(MouseButton::Left, cx.listener(T::on_mouse_down))
        .on_mouse_up(MouseButton::Left, cx.listener(T::on_mouse_up))
        .on_mouse_up_out(MouseButton::Left, cx.listener(T::on_mouse_up))
}

pub(crate) fn with_multiline_actions<T: TextEditor>(field: Div, cx: &mut Context<T>) -> Div {
    field
        .on_action(cx.listener(T::up))
        .on_action(cx.listener(T::down))
        .on_action(cx.listener(T::select_up))
        .on_action(cx.listener(T::select_down))
        .on_action(cx.listener(T::undo))
        .on_action(cx.listener(T::redo))
}

macro_rules! forward_input_handler {
    ($editor:ty) => {
        impl $crate::text_editing::EntityInputHandler for $editor {
            fn text_for_range(
                &mut self,
                range_utf16: std::ops::Range<usize>,
                actual_range: &mut Option<std::ops::Range<usize>>,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> Option<String> {
                $crate::text_editing::TextEditor::input_text_for_range(
                    self,
                    &range_utf16,
                    actual_range,
                )
            }

            fn selected_text_range(
                &mut self,
                _ignore_disabled_input: bool,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> Option<gpui::UTF16Selection> {
                Some($crate::text_editing::TextEditor::input_selection(self))
            }

            fn marked_text_range(
                &self,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> Option<std::ops::Range<usize>> {
                $crate::text_editing::TextEditor::input_marked_range(self)
            }

            fn unmark_text(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) {
                $crate::text_editing::TextEditor::input_unmark(self);
            }

            fn replace_text_in_range(
                &mut self,
                range_utf16: Option<std::ops::Range<usize>>,
                new_text: &str,
                _: &mut gpui::Window,
                cx: &mut gpui::Context<Self>,
            ) {
                $crate::text_editing::TextEditor::input_replace(self, range_utf16, new_text, cx);
            }

            fn replace_and_mark_text_in_range(
                &mut self,
                range_utf16: Option<std::ops::Range<usize>>,
                new_text: &str,
                new_selected_range_utf16: Option<std::ops::Range<usize>>,
                _: &mut gpui::Window,
                cx: &mut gpui::Context<Self>,
            ) {
                let composition = $crate::text_editing::Composition {
                    replaced_utf16: range_utf16,
                    text: new_text,
                    selected_utf16_in_text: new_selected_range_utf16,
                };
                $crate::text_editing::TextEditor::input_compose(self, composition, cx);
            }

            fn bounds_for_range(
                &mut self,
                range_utf16: std::ops::Range<usize>,
                element_bounds: gpui::Bounds<gpui::Pixels>,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> Option<gpui::Bounds<gpui::Pixels>> {
                $crate::text_editing::TextEditor::input_bounds_for_range(
                    self,
                    &range_utf16,
                    element_bounds,
                )
            }

            fn character_index_for_point(
                &mut self,
                point: gpui::Point<gpui::Pixels>,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> Option<usize> {
                $crate::text_editing::TextEditor::input_index_for_point(self, point)
            }
        }
    };
}

pub(crate) use forward_input_handler;

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::highlight::Language;
    use crate::test_support::{in_test_app, install_presentation};
    use crate::text_drag::ScrollAxis;
    use crate::{CodeEditor, TextArea, TextInput};
    use gpui::{Render, TestAppContext, point};

    type Scenario = fn(&mut TestAppContext);

    trait Harness: TextEditor + EntityInputHandler + Render + Sized + 'static {
        fn fresh(cx: &mut Context<Self>) -> Self;

        fn load(&mut self, content: &str, cx: &mut Context<Self>);

        fn overflowing() -> String {
            (0..300)
                .map(|row| format!("row {row}"))
                .collect::<Vec<_>>()
                .join("\n")
        }
    }

    impl Harness for TextInput {
        fn fresh(cx: &mut Context<Self>) -> Self {
            TextInput::new("placeholder", cx)
        }

        fn load(&mut self, content: &str, cx: &mut Context<Self>) {
            self.set_content(content.to_owned(), cx);
        }

        fn overflowing() -> String {
            "long field ".repeat(300)
        }
    }

    impl Harness for TextArea {
        fn fresh(cx: &mut Context<Self>) -> Self {
            TextArea::new("placeholder", cx)
        }

        fn load(&mut self, content: &str, cx: &mut Context<Self>) {
            self.set_content(content.to_owned(), cx);
        }
    }

    impl Harness for CodeEditor {
        fn fresh(cx: &mut Context<Self>) -> Self {
            CodeEditor::new(Language::Rhai, "placeholder", cx)
        }

        fn load(&mut self, content: &str, cx: &mut Context<Self>) {
            self.set_content(content.to_owned(), cx);
        }
    }

    fn on<T: Harness, R>(
        cx: &mut TestAppContext,
        content: &str,
        act: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
    ) -> R {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| T::fresh(cx));
        window
            .update(cx, |editor, window, cx| {
                editor.load(content, cx);
                act(editor, window, cx)
            })
            .unwrap()
    }

    const POINTER_OUTSIDE: Pixels = px(50.0);
    const TICK_HANG_GUARD: usize = 100_000;

    fn on_painted<T: Harness, R>(
        cx: &mut TestAppContext,
        content: &str,
        act: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> R {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| T::fresh(cx));
        window
            .update(cx, |editor, _window, cx| editor.load(content, cx))
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |editor, _window, cx| act(editor, cx))
            .unwrap()
    }

    #[derive(Debug, PartialEq)]
    struct Shape {
        text: String,
        selected: Range<usize>,
        marked: Option<Range<usize>>,
    }

    fn shape(editor: &impl TextEditor) -> Shape {
        let buffer = editor.buffer();
        Shape {
            text: buffer.as_str().to_owned(),
            selected: buffer.selected_range().clone(),
            marked: buffer.marked_range().cloned(),
        }
    }

    mod insert_text {
        use super::*;

        fn lands_at_caret<T: Harness>(cx: &mut TestAppContext) {
            let got = on::<T, _>(cx, "abcd", |editor, _window, cx| {
                editor.move_to(3, cx);
                editor.insert_text("%x%", cx);
                shape(editor)
            });

            assert_eq!(
                got,
                Shape {
                    text: "abc%x%d".to_owned(),
                    selected: 6..6,
                    marked: None,
                }
            );
        }

        #[rstest]
        #[case::text_input(lands_at_caret::<TextInput> as Scenario)]
        #[case::text_area(lands_at_caret::<TextArea> as Scenario)]
        #[case::code_editor(lands_at_caret::<CodeEditor> as Scenario)]
        fn lands_at_caret_advancing_it(#[case] scenario: Scenario) {
            in_test_app(scenario);
        }

        fn replaces_selection<T: Harness>(cx: &mut TestAppContext) {
            let text = on::<T, _>(cx, "hello", |editor, _window, cx| {
                editor.move_to(1, cx);
                editor.select_to(4, cx);
                editor.insert_text("%x%", cx);
                editor.buffer().as_str().to_owned()
            });

            assert_eq!(text, "h%x%o");
        }

        #[rstest]
        #[case::text_input(replaces_selection::<TextInput> as Scenario)]
        #[case::text_area(replaces_selection::<TextArea> as Scenario)]
        #[case::code_editor(replaces_selection::<CodeEditor> as Scenario)]
        fn replaces_selected_text(#[case] scenario: Scenario) {
            in_test_app(scenario);
        }
    }

    mod drag_select {
        use super::*;

        fn start_drag_at<T: Harness>(editor: &mut T, offset: usize, cx: &mut Context<T>) {
            editor.move_to(offset, cx);
            editor.motion().drag_selecting = true;
        }

        fn past_start(viewport: DragViewport) -> Point<Pixels> {
            let center = viewport.bounds.center();
            match viewport.axis {
                ScrollAxis::Horizontal => point(viewport.bounds.left() - POINTER_OUTSIDE, center.y),
                ScrollAxis::Vertical => point(center.x, viewport.bounds.top() - POINTER_OUTSIDE),
            }
        }

        fn past_end(viewport: DragViewport) -> Point<Pixels> {
            let center = viewport.bounds.center();
            match viewport.axis {
                ScrollAxis::Horizontal => {
                    point(viewport.bounds.right() + POINTER_OUTSIDE, center.y)
                }
                ScrollAxis::Vertical => point(center.x, viewport.bounds.bottom() + POINTER_OUTSIDE),
            }
        }

        fn pointer_past_fitting_document<T: Harness>(cx: &mut TestAppContext) {
            let selections = on_painted::<T, _>(cx, "abc def", |editor, cx| {
                let viewport = editor.drag_viewport().expect("the field was painted");
                start_drag_at(editor, 3, cx);
                editor.drag_pointer_moved(past_end(viewport), Some(MouseButton::Left), cx);
                let to_end = editor.buffer().selected_range().clone();
                editor.drag_pointer_moved(past_start(viewport), Some(MouseButton::Left), cx);
                let to_start = editor.buffer().selected_range().clone();
                (to_end, to_start)
            });

            assert_eq!(selections, (3..7, 0..3));
        }

        #[rstest]
        #[case::text_input(pointer_past_fitting_document::<TextInput> as Scenario)]
        #[case::text_area(pointer_past_fitting_document::<TextArea> as Scenario)]
        #[case::code_editor(pointer_past_fitting_document::<CodeEditor> as Scenario)]
        fn pointer_past_fitting_document_selects_up_to_edge(#[case] scenario: Scenario) {
            in_test_app(scenario);
        }

        fn drag_outside_scrolls_to_end<T: Harness>(cx: &mut TestAppContext) {
            let content = T::overflowing();
            let (armed, scrolled_in_steps, settled, selected, ticker_left) =
                on_painted::<T, _>(cx, &content, |editor, cx| {
                    start_drag_at(editor, 0, cx);
                    editor.set_drag_scroll(px(0.0));
                    let viewport = editor.drag_viewport().expect("the field was painted");
                    editor.drag_pointer_moved(past_end(viewport), Some(MouseButton::Left), cx);
                    let armed = editor.motion().drag_ticker.is_some();
                    let mut ticks = 0;
                    while editor.tick_drag_scroll(cx) && ticks < TICK_HANG_GUARD {
                        ticks += 1;
                    }
                    (
                        armed,
                        ticks > 1,
                        editor.drag_viewport().expect("the field was painted"),
                        editor.buffer().selected_range().clone(),
                        editor.motion().drag_ticker.is_some(),
                    )
                });

            assert_eq!(
                (
                    armed,
                    scrolled_in_steps,
                    settled.scroll == settled.max_scroll,
                    selected,
                    ticker_left
                ),
                (true, true, true, 0..content.len(), false)
            );
        }

        #[rstest]
        #[case::text_input(drag_outside_scrolls_to_end::<TextInput> as Scenario)]
        #[case::text_area(drag_outside_scrolls_to_end::<TextArea> as Scenario)]
        #[case::code_editor(drag_outside_scrolls_to_end::<CodeEditor> as Scenario)]
        fn held_pointer_past_field_scrolls_to_end_selecting_everything(#[case] scenario: Scenario) {
            in_test_app(scenario);
        }

        fn pointer_inside_arms_no_ticker<T: Harness>(cx: &mut TestAppContext) {
            let content = T::overflowing();
            let armed = on_painted::<T, _>(cx, &content, |editor, cx| {
                let viewport = editor.drag_viewport().expect("the field was painted");
                start_drag_at(editor, 0, cx);
                editor.drag_pointer_moved(viewport.bounds.center(), Some(MouseButton::Left), cx);
                editor.motion().drag_ticker.is_some()
            });

            assert!(!armed);
        }

        #[rstest]
        #[case::text_input(pointer_inside_arms_no_ticker::<TextInput> as Scenario)]
        #[case::text_area(pointer_inside_arms_no_ticker::<TextArea> as Scenario)]
        #[case::code_editor(pointer_inside_arms_no_ticker::<CodeEditor> as Scenario)]
        fn pointer_inside_field_starts_no_scrolling(#[case] scenario: Scenario) {
            in_test_app(scenario);
        }

        fn released_button_ends_drag<T: Harness>(cx: &mut TestAppContext) {
            let content = T::overflowing();
            let (selecting, pointer, ticker, selection_kept) =
                on_painted::<T, _>(cx, &content, |editor, cx| {
                    let viewport = editor.drag_viewport().expect("the field was painted");
                    start_drag_at(editor, 0, cx);
                    editor.drag_pointer_moved(past_end(viewport), Some(MouseButton::Left), cx);
                    let held = editor.buffer().selected_range().clone();
                    editor.drag_pointer_moved(viewport.bounds.center(), None, cx);
                    let selection_kept = editor.buffer().selected_range() == &held;
                    let motion = editor.motion();
                    (
                        motion.drag_selecting,
                        motion.drag_pointer,
                        motion.drag_ticker.is_some(),
                        selection_kept,
                    )
                });

            assert_eq!(
                (selecting, pointer, ticker, selection_kept),
                (false, None, false, true)
            );
        }

        #[rstest]
        #[case::text_input(released_button_ends_drag::<TextInput> as Scenario)]
        #[case::text_area(released_button_ends_drag::<TextArea> as Scenario)]
        #[case::code_editor(released_button_ends_drag::<CodeEditor> as Scenario)]
        fn button_released_outside_window_ends_drag_on_next_move(#[case] scenario: Scenario) {
            in_test_app(scenario);
        }

        fn move_without_drag_is_ignored<T: Harness>(cx: &mut TestAppContext) {
            let (selected, pointer) = on_painted::<T, _>(cx, "abc def", |editor, cx| {
                let viewport = editor.drag_viewport().expect("the field was painted");
                editor.move_to(3, cx);
                editor.drag_pointer_moved(past_end(viewport), Some(MouseButton::Left), cx);
                (
                    editor.buffer().selected_range().clone(),
                    editor.motion().drag_pointer,
                )
            });

            assert_eq!((selected, pointer), (3..3, None));
        }

        #[rstest]
        #[case::text_input(move_without_drag_is_ignored::<TextInput> as Scenario)]
        #[case::text_area(move_without_drag_is_ignored::<TextArea> as Scenario)]
        #[case::code_editor(move_without_drag_is_ignored::<CodeEditor> as Scenario)]
        fn move_without_drag_leaves_selection_alone(#[case] scenario: Scenario) {
            in_test_app(scenario);
        }
    }

    mod composition {
        use super::*;

        type Update = (&'static str, Option<Range<usize>>);
        type Composer = fn(&mut TestAppContext, Composition) -> (Shape, bool);

        const TEXT_INPUT: Composer = compose::<TextInput>;
        const TEXT_AREA: Composer = compose::<TextArea>;
        const CODE_EDITOR: Composer = compose::<CodeEditor>;

        #[derive(Clone)]
        struct Composition {
            seed: &'static str,
            caret: usize,
            updates: &'static [Update],
        }

        fn selection_is_sound(shape: &Shape) -> bool {
            let Shape { text, selected, .. } = shape;
            selected.start <= selected.end
                && selected.end <= text.len()
                && text.is_char_boundary(selected.start)
                && text.is_char_boundary(selected.end)
        }

        fn compose<T: Harness>(cx: &mut TestAppContext, case: Composition) -> (Shape, bool) {
            on::<T, _>(cx, case.seed, |editor, window, cx| {
                editor.move_to(case.caret, cx);
                let mut sound = true;
                for (text, selected) in case.updates {
                    editor.replace_and_mark_text_in_range(None, text, selected.clone(), window, cx);
                    sound &= selection_is_sound(&shape(editor));
                }
                (shape(editor), sound)
            })
        }

        const KANA_OVER_LATIN: Composition = Composition {
            seed: "",
            caret: 0,
            updates: &[("k", Some(1..1)), ("\u{304B}", Some(1..1))],
        };
        const ASTRAL_AFTER_PREFIX: Composition = Composition {
            seed: "ab",
            caret: 2,
            updates: &[("n", Some(1..1)), ("\u{65E5}\u{1F600}", Some(1..3))],
        };
        const MID_TEXT: Composition = Composition {
            seed: "ab",
            caret: 1,
            updates: &[("s", Some(1..1)), ("\u{3059}", Some(0..1))],
        };
        const SELECTION_PAST_COMPOSED: Composition = Composition {
            seed: "",
            caret: 0,
            updates: &[("\u{304B}", Some(5..9))],
        };
        const REVERSED_SELECTION: Composition = Composition {
            seed: "",
            caret: 0,
            updates: &[("\u{65E5}\u{672C}", Some(Range { start: 2, end: 1 }))],
        };
        const NO_SELECTION: Composition = Composition {
            seed: "xy",
            caret: 1,
            updates: &[("\u{304B}", None)],
        };

        #[rstest]
        #[case::kana_replaces_latin_pre_edit(KANA_OVER_LATIN, ("\u{304B}", 3..3, Some(0..3)))]
        #[case::astral_emoji_after_prefix(
            ASTRAL_AFTER_PREFIX,
            ("ab\u{65E5}\u{1F600}", 5..9, Some(2..9))
        )]
        #[case::mid_text_selects_inside_composed(MID_TEXT, ("a\u{3059}b", 1..4, Some(1..4)))]
        #[case::selection_past_composed_clamps_to_end(
            SELECTION_PAST_COMPOSED,
            ("\u{304B}", 3..3, Some(0..3))
        )]
        #[case::reversed_selection_collapses_at_start(
            REVERSED_SELECTION,
            ("\u{65E5}\u{672C}", 6..6, Some(0..6))
        )]
        #[case::no_selection_leaves_caret_after_composed(
            NO_SELECTION,
            ("x\u{304B}y", 4..4, Some(1..4))
        )]
        fn selection_is_relative_to_composed_text(
            #[case] case: Composition,
            #[case] expected: (&'static str, Range<usize>, Option<Range<usize>>),
            #[values(TEXT_INPUT, TEXT_AREA, CODE_EDITOR)] editor: Composer,
        ) {
            in_test_app(move |cx| {
                let (got, _) = editor(cx, case);
                let (text, selected, marked) = expected;

                assert_eq!(
                    got,
                    Shape {
                        text: text.to_owned(),
                        selected,
                        marked,
                    }
                );
            });
        }

        #[rstest]
        #[case::kana_replaces_latin_pre_edit(KANA_OVER_LATIN)]
        #[case::astral_emoji_after_prefix(ASTRAL_AFTER_PREFIX)]
        #[case::mid_text(MID_TEXT)]
        #[case::selection_past_composed(SELECTION_PAST_COMPOSED)]
        #[case::reversed_selection(REVERSED_SELECTION)]
        #[case::no_selection(NO_SELECTION)]
        fn every_update_keeps_selection_on_char_boundaries_inside_text(
            #[case] case: Composition,
            #[values(TEXT_INPUT, TEXT_AREA, CODE_EDITOR)] editor: Composer,
        ) {
            in_test_app(move |cx| {
                let (_, sound) = editor(cx, case);

                assert!(sound);
            });
        }

        fn type_after_unmarked_composition<T: Harness>(cx: &mut TestAppContext) {
            let got = on::<T, _>(cx, "", |editor, window, cx| {
                editor.replace_and_mark_text_in_range(None, "k", Some(1..1), window, cx);
                editor.replace_and_mark_text_in_range(None, "\u{304B}", Some(1..1), window, cx);
                editor.unmark_text(window, cx);
                editor.replace_text_in_range(None, "x", window, cx);
                shape(editor)
            });

            assert_eq!(
                got,
                Shape {
                    text: "\u{304B}x".to_owned(),
                    selected: 4..4,
                    marked: None,
                }
            );
        }

        #[rstest]
        #[case::text_input(type_after_unmarked_composition::<TextInput> as Scenario)]
        #[case::text_area(type_after_unmarked_composition::<TextArea> as Scenario)]
        #[case::code_editor(type_after_unmarked_composition::<CodeEditor> as Scenario)]
        fn typing_after_unmark_appends_after_whole_char(#[case] scenario: Scenario) {
            in_test_app(scenario);
        }
    }

    mod text_for_range {
        use super::*;

        type RangeRead = (Option<String>, Option<Range<usize>>);
        type Reader = fn(&mut TestAppContext, Range<usize>) -> RangeRead;

        const TEXT_INPUT: Reader = read_range::<TextInput>;
        const TEXT_AREA: Reader = read_range::<TextArea>;
        const CODE_EDITOR: Reader = read_range::<CodeEditor>;

        fn read_range<T: Harness>(cx: &mut TestAppContext, range: Range<usize>) -> RangeRead {
            on::<T, _>(cx, "a\u{1F600}b", |editor, window, cx| {
                let mut actual = None;
                let text = editor.text_for_range(range, &mut actual, window, cx);
                (text, actual)
            })
        }

        #[rstest]
        #[case::end_past_text(1..99, "\u{1F600}b", 1..4)]
        #[case::inside_astral_char(1..2, "\u{1F600}", 1..3)]
        #[case::start_past_text(7..9, "", 4..4)]
        fn clamps_out_of_range(
            #[case] range: Range<usize>,
            #[case] text: &'static str,
            #[case] actual: Range<usize>,
            #[values(TEXT_INPUT, TEXT_AREA, CODE_EDITOR)] editor: Reader,
        ) {
            in_test_app(move |cx| {
                assert_eq!(editor(cx, range), (Some(text.to_owned()), Some(actual)));
            });
        }

        #[rstest]
        fn refuses_reversed_range(#[values(TEXT_INPUT, TEXT_AREA, CODE_EDITOR)] editor: Reader) {
            in_test_app(move |cx| {
                let reversed = Range { start: 3, end: 1 };

                assert_eq!(editor(cx, reversed.clone()), (None, Some(reversed)));
            });
        }
    }

    #[rstest]
    #[case::above_first_row(px(0.0), false, px(100.0), px(0.0))]
    #[case::above_mid_row(px(40.0), false, px(100.0), px(30.0))]
    #[case::below_mid_row(px(40.0), true, px(100.0), px(70.0))]
    #[case::below_near_end(px(60.0), true, px(100.0), px(90.0))]
    #[case::below_last_row_clamps_inside(px(80.0), true, px(100.0), px(99.0))]
    #[case::below_single_row(px(0.0), true, px(20.0), px(19.0))]
    #[case::empty_content(px(0.0), true, px(0.0), px(0.0))]
    #[case::content_thinner_than_inset(px(0.0), true, px(0.5), px(0.0))]
    fn vertical_probe_lands_mid_row_inside_content(
        #[case] caret_y: Pixels,
        #[case] below: bool,
        #[case] content_height: Pixels,
        #[case] want: Pixels,
    ) {
        assert_eq!(
            vertical_probe_y(caret_y, px(20.0), below, content_height),
            want
        );
    }
}
