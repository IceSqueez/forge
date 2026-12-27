mod element;
mod layout;
pub(crate) mod lines;

use std::ops::{Range, RangeInclusive};
use std::rc::Rc;

use gpui::{
    AbsoluteLength, Action, App, Bounds, ClipboardItem, Context, CursorStyle, EventEmitter,
    FocusHandle, Focusable, KeyBinding, KeyBindingContextPredicate, Pixels, Point, Rems,
    ScrollEvent, SharedString, Subscription, Window, actions, div, point, prelude::*, px,
};

use crate::caret_blink::{CaretBlink, CaretHost, watch_focus};
use crate::focus_reveal::ReportsRevealBounds;
use crate::highlight::Language;
use crate::palette::{FORGE_DEFAULT, ForgePalette};
use crate::presentation::{ActivePresentation, Presentation};
use crate::text_buffer::TextBuffer;
use crate::text_drag::{DragViewport, ScrollAxis};
use crate::text_editing::*;
use crate::text_input::{CommitFocusedField, FocusNextField, FocusPreviousField, InputEvent};
use crate::tokens::{BASE_REM_PX, BORDER_THIN, Density, FONT_XS, Radius, Spacing, radius, spacing};

use element::{CodeEditorElement, PAD_Y};
use layout::{Geometry, Lines};

const KEY_CONTEXT: &str = "ForgeCodeEditor";
const INDENT_UNIT: &str = "  ";
const SAVE_CHORD: &str = "secondary-s";
const LEAVE_CHORD: &str = "escape";
const COMPACT_FIELD_ROWS: RangeInclusive<usize> = 1..=4;

actions!(forge_code_editor, [Indent, Outdent, SaveCode, LeaveEditor]);

pub fn bind_code_editor_keys(cx: &mut App) {
    let mut bindings = editing_key_bindings(KEY_CONTEXT);
    bindings.push(KeyBinding::new("tab", Indent, Some(KEY_CONTEXT)));
    bindings.push(KeyBinding::new("shift-tab", Outdent, Some(KEY_CONTEXT)));
    bindings.extend(os_resolved_binding(SAVE_CHORD, Box::new(SaveCode), cx));
    bindings.push(KeyBinding::new(LEAVE_CHORD, LeaveEditor, Some(KEY_CONTEXT)));
    cx.bind_keys(bindings);
}

fn os_resolved_binding(chord: &str, action: Box<dyn Action>, cx: &App) -> Option<KeyBinding> {
    let context = KeyBindingContextPredicate::parse(KEY_CONTEXT).ok()?;
    KeyBinding::load(chord, action, Some(Rc::new(context)), false, None, cx).ok()
}

pub struct CodeEditor {
    focus_handle: FocusHandle,
    buffer: TextBuffer,
    lines: Lines,
    geometry: Geometry,
    placeholder: SharedString,
    palette: ForgePalette,
    font_size: Rems,
    line_height: AbsoluteLength,
    rem_size: Pixels,
    gutter_marks: Vec<usize>,
    field_rows: Option<RangeInclusive<usize>>,
    compact: bool,
    density: Density,
    rendered_rows: usize,
    last_bounds: Option<Bounds<Pixels>>,
    text_left: Pixels,
    scroll_offset: Pixels,
    follow_caret: bool,
    motion: CaretMotion,
    caret: CaretBlink,
    committed: SharedString,
    _presentation_sub: Subscription,
}

impl EventEmitter<InputEvent> for CodeEditor {}

impl CaretHost for CodeEditor {
    fn caret(&mut self) -> &mut CaretBlink {
        &mut self.caret
    }

    fn focus_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_on_leave(cx);
    }
}

impl CodeEditor {
    pub fn new(
        language: Language,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut editor = Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            buffer: TextBuffer::default(),
            lines: Lines::new(language),
            geometry: Geometry::default(),
            placeholder: placeholder.into(),
            palette: FORGE_DEFAULT,
            font_size: FONT_XS,
            line_height: (FONT_XS * LINE_HEIGHT_RATIO).into(),
            rem_size: px(BASE_REM_PX),
            gutter_marks: Vec::new(),
            field_rows: None,
            compact: false,
            density: Density::default(),
            rendered_rows: 0,
            last_bounds: None,
            text_left: px(0.0),
            scroll_offset: px(0.0),
            follow_caret: false,
            motion: CaretMotion::default(),
            caret: CaretBlink::new(),
            committed: SharedString::default(),
            _presentation_sub: cx.observe_global::<Presentation>(Self::on_presentation_changed),
        };
        editor.adopt_presentation(cx);
        editor
    }

    #[must_use]
    pub fn with_font_size(mut self, size: Rems) -> Self {
        self.font_size = size;
        self.line_height = (size * LINE_HEIGHT_RATIO).into();
        self
    }

    #[must_use]
    pub fn with_line_height(mut self, line_height: impl Into<AbsoluteLength>) -> Self {
        self.line_height = line_height.into();
        self
    }

    #[must_use]
    pub fn with_field_rows(mut self, rows: RangeInclusive<usize>) -> Self {
        self.field_rows = Some(rows);
        self
    }

    #[must_use]
    pub fn compact_field(mut self) -> Self {
        self.field_rows = Some(COMPACT_FIELD_ROWS);
        self.compact = true;
        self
    }

    pub fn content(&self) -> &str {
        self.buffer.as_str()
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn set_content(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        self.committed = text.clone();
        self.buffer.reset(text.into());
        self.buffer.move_to(0);
        self.lines.sync(self.buffer.text());
        self.geometry.invalidate();
        self.motion.goal_x = None;
        self.scroll_offset = px(0.0);
        self.follow_caret = false;
        cx.notify();
    }

    pub fn replace_content_in_place(&mut self, text: &str, cx: &mut Context<Self>) {
        if text == self.buffer.as_str() {
            return;
        }
        self.motion.goal_x = None;
        self.buffer.replace_all_keeping_caret_line(text);
        self.edited(cx);
        self.follow_caret = false;
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_content("", cx);
    }

    pub fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        if self.lines.set_language(language) {
            self.geometry.invalidate();
            cx.notify();
        }
    }

    pub fn set_gutter_marks(&mut self, lines: Vec<usize>, cx: &mut Context<Self>) {
        self.gutter_marks = lines;
        cx.notify();
    }

    pub fn insert_at_caret(&mut self, text: &str, cx: &mut Context<Self>) {
        self.insert_text(text, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    fn adopt_presentation(&mut self, cx: &App) {
        self.density = cx.density();
        let palette = cx.palette();
        if self.palette != palette {
            self.palette = palette;
            self.lines.reset_payloads();
            self.geometry.invalidate();
        }
    }

    fn on_presentation_changed(&mut self, cx: &mut Context<Self>) {
        self.adopt_presentation(cx);
        cx.notify();
    }

    fn at_rem(&self, length: Rems) -> Pixels {
        length.to_pixels(self.rem_size)
    }

    fn line_height_px(&self) -> Pixels {
        self.line_height.to_pixels(self.rem_size)
    }

    fn pad_y(&self) -> Pixels {
        if self.compact {
            self.at_rem(spacing(Spacing::Xs, self.density))
        } else {
            self.at_rem(PAD_Y)
        }
    }

    fn content_rows(&self) -> usize {
        if self.compact {
            self.geometry
                .row_count(&self.lines)
                .unwrap_or_else(|| self.lines.len())
        } else {
            self.lines.len()
        }
    }

    fn rows_outgrew_render(&self) -> bool {
        self.compact && self.content_rows() != self.rendered_rows
    }

    fn field_height(&self, rows: &RangeInclusive<usize>) -> Pixels {
        let shown = self.content_rows().max(*rows.start()).min(*rows.end());
        let pad_y = self.pad_y();
        self.line_height_px() * shown as f32 + pad_y + pad_y + BORDER_THIN + BORDER_THIN
    }

    fn gutter_corner_radius(&self) -> Pixels {
        match self.field_rows {
            Some(_) => self.at_rem(radius(Radius::Md)) - BORDER_THIN,
            None => px(0.0),
        }
    }

    fn insert_newline(&mut self, _: &InsertNewline, _: &mut Window, cx: &mut Context<Self>) {
        if !self.compact {
            self.edit(TextBuffer::insert_newline_keeping_indent, cx);
        }
    }

    fn indent(&mut self, _: &Indent, window: &mut Window, cx: &mut Context<Self>) {
        if self.compact {
            self.focus_handle
                .dispatch_action(&FocusNextField, window, cx);
            return;
        }
        self.edit(|buffer| buffer.indent(INDENT_UNIT), cx);
    }

    fn outdent(&mut self, _: &Outdent, window: &mut Window, cx: &mut Context<Self>) {
        if self.compact {
            self.focus_handle
                .dispatch_action(&FocusPreviousField, window, cx);
            return;
        }
        self.edit(|buffer| buffer.outdent(INDENT_UNIT), cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx
            .read_from_clipboard()
            .as_ref()
            .and_then(ClipboardItem::text)
        {
            self.insert_text(&text, cx);
        }
    }

    fn cancel_composition(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.buffer.discard_marked() {
            return false;
        }
        self.motion.goal_x = None;
        self.edited(cx);
        true
    }

    fn commit_focused_field(
        &mut self,
        _: &CommitFocusedField,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_on_leave(cx);
    }

    fn commit_on_leave(&mut self, cx: &mut Context<Self>) {
        if self.committed.as_ref() == self.buffer.as_str() {
            return;
        }
        self.committed = SharedString::from(self.buffer.text().clone());
        cx.emit(InputEvent::Blurred(self.committed.clone()));
    }

    fn on_scroll_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(self.line_height_px()).y;
        if delta == px(0.0) {
            return;
        }
        let next = (self.scroll_offset - delta).clamp(px(0.0), self.max_scroll());
        if next != self.scroll_offset {
            self.scroll_offset = next;
            self.follow_caret = false;
            cx.notify();
        }
    }

    fn max_scroll(&self) -> Pixels {
        let view_height = self
            .last_bounds
            .map_or(px(0.0), |bounds| bounds.size.height);
        let pad_y = self.pad_y();
        (self.geometry.total() + pad_y + pad_y - view_height).max(px(0.0))
    }

    fn shape_around(&mut self, index: usize, window: &mut Window) {
        let first = index.saturating_sub(1);
        let last = (index + 1).min(self.lines.len().saturating_sub(1));
        for line in first..=last {
            self.geometry
                .shape_line(&mut self.lines, line, &self.palette, window);
        }
        self.geometry.refresh(&self.lines);
    }
}

impl TextEditor for CodeEditor {
    fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    fn buffer_mut(&mut self) -> &mut TextBuffer {
        &mut self.buffer
    }

    fn motion(&mut self) -> &mut CaretMotion {
        &mut self.motion
    }

    fn reveal_caret(&mut self) {
        self.follow_caret = true;
    }

    fn drag_viewport(&self) -> Option<DragViewport> {
        Some(DragViewport {
            bounds: self.last_bounds?,
            axis: ScrollAxis::Vertical,
            scroll: self.scroll_offset,
            max_scroll: self.max_scroll(),
            line_height: self.line_height_px(),
        })
    }

    fn set_drag_scroll(&mut self, scroll: Pixels) {
        self.scroll_offset = scroll;
        self.follow_caret = false;
    }

    fn sync_after_edit(&mut self) {
        if self.lines.sync(self.buffer.text()) {
            self.geometry.invalidate();
        }
    }

    fn offset_for_position(&self, position: Point<Pixels>) -> usize {
        let Some(bounds) = self.last_bounds else {
            return 0;
        };
        let x = position.x - bounds.left() - self.text_left;
        let y = (position.y - bounds.top() - self.pad_y() + self.scroll_offset).max(px(0.0));
        self.geometry.offset_for_point(&self.lines, point(x, y))
    }

    fn bounds_for_offsets(
        &self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let line_height = self.geometry.metrics()?.line_height;
        let start = self.geometry.point_for_offset(&self.lines, range.start)?;
        let origin = point(
            element_bounds.left() + self.text_left + start.x,
            element_bounds.top() + self.pad_y() + start.y - self.scroll_offset,
        );
        Some(Bounds::from_corners(
            origin,
            point(origin.x, origin.y + line_height),
        ))
    }

    fn vertical_target(
        &mut self,
        below: bool,
        goal_x: Option<Pixels>,
        window: &mut Window,
    ) -> Option<(Pixels, usize)> {
        let cursor = self.buffer.cursor();
        self.shape_around(self.lines.line_index_at(cursor), window);
        let line_height = self.geometry.metrics()?.line_height;
        let caret = self.geometry.point_for_offset(&self.lines, cursor)?;
        let goal_x = goal_x.unwrap_or(caret.x);
        let probe_y = vertical_probe_y(caret.y, line_height, below, self.geometry.total());
        let target = self
            .geometry
            .offset_for_point(&self.lines, point(goal_x, probe_y));
        Some((goal_x, target))
    }
}

forward_input_handler!(CodeEditor);

impl Focusable for CodeEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CodeEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rem_size = window.rem_size();
        let focus = self.focus_handle.clone();
        watch_focus(self, &focus, window, cx);
        let focused = focus.is_focused(window);
        let editor_handle = cx.entity().downgrade();
        let leave_focus = focus.clone();
        let stuck_focus = focus.clone();

        let editor = div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::insert_newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::commit_focused_field))
            .on_action(move |_: &LeaveEditor, window, cx| {
                let composing = editor_handle
                    .update(cx, |editor, cx| editor.cancel_composition(cx))
                    .unwrap_or(false);
                if composing {
                    return;
                }
                leave_focus.dispatch_action(&FocusNextField, window, cx);
                cx.propagate();
            })
            .on_action(move |_: &FocusNextField, window, cx| {
                window.focus_next(cx);
                if stuck_focus.is_focused(window) {
                    cx.propagate();
                }
            })
            .on_action(|_: &FocusPreviousField, window, cx| window.focus_prev(cx))
            .on_scroll(cx.listener(Self::on_scroll_wheel))
            .reports_reveal_bounds();
        let editor = with_multiline_actions(with_editing_actions(editor, cx), cx)
            .w_full()
            .overflow_hidden()
            .font_family(cx.mono_family())
            .text_size(self.font_size)
            .text_color(self.palette.text_primary)
            .line_height(self.line_height);
        self.rendered_rows = self.content_rows();
        let editor = match self.field_rows.as_ref().map(|rows| self.field_height(rows)) {
            Some(height) => editor
                .h(height)
                .flex_none()
                .bg(self.palette.shell)
                .border(BORDER_THIN)
                .border_color(if focused {
                    self.palette.border_active
                } else {
                    self.palette.border_input
                })
                .rounded(radius(Radius::Md)),
            None => editor.flex_1().min_h(px(0.0)).bg(self.palette.base),
        };
        editor.child(CodeEditorElement::new(cx.entity()))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::test_support::{in_test_app, install_presentation};
    use crate::tokens::design_px;
    use gpui::{Entity, TestAppContext, VisualTestContext};

    const LOADED: &str = "let a = 1;\nlet b=2;";
    const TYPED: &str = "!";

    struct Heard {
        seen: Vec<String>,
        _sub: Subscription,
    }

    fn label(event: &InputEvent) -> String {
        match event {
            InputEvent::Changed(text) => format!("changed:{text}"),
            InputEvent::Submitted(text) => format!("submitted:{text}"),
            InputEvent::Blurred(text) => format!("blurred:{text}"),
            InputEvent::Cancelled => "cancelled".to_owned(),
        }
    }

    fn events_while(
        cx: &mut TestAppContext,
        act: impl FnOnce(&Entity<CodeEditor>, &mut VisualTestContext),
    ) -> Vec<String> {
        install_presentation(cx);
        let (editor, vcx) =
            cx.add_window_view(|_window, cx| CodeEditor::new(Language::Rhai, "", cx));
        vcx.update(|window, _cx| window.activate_window());
        vcx.update(|_window, cx| editor.update(cx, |editor, cx| editor.set_content(LOADED, cx)));
        let heard = vcx.update(|_window, cx| {
            cx.new(|cx| Heard {
                seen: Vec::new(),
                _sub: cx.subscribe(&editor, |this: &mut Heard, _editor, event, _cx| {
                    this.seen.push(label(event));
                }),
            })
        });
        vcx.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
        vcx.run_until_parked();

        act(&editor, vcx);
        vcx.run_until_parked();

        vcx.update(|_window, cx| heard.read(cx).seen.clone())
    }

    fn type_more(editor: &Entity<CodeEditor>, vcx: &mut VisualTestContext) {
        vcx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.replace_text_in_range(None, TYPED, window, cx);
            });
        });
    }

    fn leave(vcx: &mut VisualTestContext) {
        vcx.update(|window, cx| window.blur(cx));
        vcx.run_until_parked();
    }

    fn refocus(editor: &Entity<CodeEditor>, vcx: &mut VisualTestContext) {
        vcx.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
        vcx.run_until_parked();
    }

    fn blurs(seen: &[String]) -> Vec<&str> {
        seen.iter()
            .map(String::as_str)
            .filter(|label| label.starts_with("blurred:"))
            .collect()
    }

    const DIALOG_CONTEXT: &str = "CodeEditorTestDialog";
    const SHELL_FALLBACK: &str = "next-field";
    const DISMISSED: &str = "dismissed";
    const SAVED: &str = "saved";

    actions!(code_editor_tests, [Dismiss]);

    #[derive(Clone, Copy)]
    struct Surroundings {
        neighbour: bool,
        dialog: bool,
        compact: bool,
    }

    struct Host {
        editor: Entity<CodeEditor>,
        neighbour: FocusHandle,
        surroundings: Surroundings,
        heard: Vec<&'static str>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut content = div()
                .size_full()
                .on_action(cx.listener(|this, _: &SaveCode, _, _| this.heard.push(SAVED)))
                .on_action(
                    cx.listener(|this, _: &FocusNextField, _, _| this.heard.push(SHELL_FALLBACK)),
                )
                .child(self.editor.clone());
            if self.surroundings.neighbour {
                content = content.child(div().track_focus(&self.neighbour).child("next"));
            }
            let mut root = div().size_full();
            if self.surroundings.dialog {
                root = root
                    .key_context(DIALOG_CONTEXT)
                    .on_action(cx.listener(|this, _: &Dismiss, _, _| this.heard.push(DISMISSED)));
            }
            root.child(content)
        }
    }

    struct Hosted {
        host: Entity<Host>,
        editor: Entity<CodeEditor>,
    }

    impl Hosted {
        fn bind_keys(cx: &mut TestAppContext) {
            cx.update(|cx| {
                bind_code_editor_keys(cx);
                cx.bind_keys([KeyBinding::new(LEAVE_CHORD, Dismiss, Some(DIALOG_CONTEXT))]);
            });
        }

        fn mount(
            cx: &mut TestAppContext,
            surroundings: Surroundings,
        ) -> (Self, &mut VisualTestContext) {
            install_presentation(cx);
            let (host, vcx) = cx.add_window_view(|_window, cx| Host {
                editor: cx.new(|cx| {
                    let editor = CodeEditor::new(Language::Rhai, "", cx);
                    if surroundings.compact {
                        editor.compact_field()
                    } else {
                        editor
                    }
                }),
                neighbour: cx.focus_handle().tab_stop(true),
                surroundings,
                heard: Vec::new(),
            });
            vcx.update(|window, _cx| window.activate_window());
            let editor = vcx.update(|_window, cx| host.read(cx).editor.clone());
            vcx.update(|_window, cx| {
                editor.update(cx, |editor, cx| editor.set_content(LOADED, cx))
            });
            vcx.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
            vcx.run_until_parked();
            (Self { host, editor }, vcx)
        }

        fn compose(&self, vcx: &mut VisualTestContext, preedit: &str) {
            vcx.update(|window, cx| {
                self.editor.update(cx, |editor, cx| {
                    editor.replace_and_mark_text_in_range(None, preedit, None, window, cx);
                });
            });
        }

        fn heard(&self, vcx: &mut VisualTestContext) -> Vec<&'static str> {
            vcx.update(|_window, cx| self.host.read(cx).heard.clone())
        }

        fn content(&self, vcx: &mut VisualTestContext) -> String {
            vcx.update(|_window, cx| self.editor.read(cx).content().to_owned())
        }

        fn focus_on(&self, vcx: &mut VisualTestContext) -> (bool, bool) {
            vcx.update(|window, cx| {
                let host = self.host.read(cx);
                (
                    self.editor.read(cx).focus_handle.is_focused(window),
                    host.neighbour.is_focused(window),
                )
            })
        }
    }

    mod commit_on_blur {
        use super::*;

        #[gpui::test]
        fn unedited_editor_commits_nothing(cx: &mut TestAppContext) {
            let seen = events_while(cx, |_editor, vcx| leave(vcx));

            assert_eq!(seen, Vec::<String>::new());
        }

        #[gpui::test]
        fn edited_editor_commits_once_across_refocus(cx: &mut TestAppContext) {
            let seen = events_while(cx, |editor, vcx| {
                type_more(editor, vcx);
                leave(vcx);
                refocus(editor, vcx);
                leave(vcx);
            });

            assert_eq!(blurs(&seen), [format!("blurred:{TYPED}{LOADED}")]);
        }

        #[gpui::test]
        fn edits_undone_to_loaded_text_commit_nothing(cx: &mut TestAppContext) {
            let seen = events_while(cx, |editor, vcx| {
                type_more(editor, vcx);
                vcx.update(|window, cx| {
                    editor.update(cx, |editor, cx| editor.undo(&Undo, window, cx));
                });
                leave(vcx);
            });

            assert_eq!(blurs(&seen), Vec::<&str>::new());
        }

        #[gpui::test]
        fn set_content_moves_baseline_so_installed_text_never_commits(cx: &mut TestAppContext) {
            let seen = events_while(cx, |editor, vcx| {
                type_more(editor, vcx);
                vcx.update(|_window, cx| {
                    editor.update(cx, |editor, cx| editor.set_content("print(1);", cx));
                });
                leave(vcx);
            });

            assert_eq!(blurs(&seen), Vec::<&str>::new());
        }
    }

    mod replace_in_place {
        use super::*;

        #[gpui::test]
        fn identical_text_announces_nothing(cx: &mut TestAppContext) {
            let seen = events_while(cx, |editor, vcx| {
                vcx.update(|_window, cx| {
                    editor.update(cx, |editor, cx| editor.replace_content_in_place(LOADED, cx));
                });
            });

            assert_eq!(seen, Vec::<String>::new());
        }

        #[gpui::test]
        fn identical_text_adds_no_undo_step(cx: &mut TestAppContext) {
            install_presentation(cx);
            let (editor, vcx) =
                cx.add_window_view(|_window, cx| CodeEditor::new(Language::Rhai, "", cx));

            let undone = vcx.update(|_window, cx| {
                editor.update(cx, |editor, cx| {
                    editor.set_content(LOADED, cx);
                    editor.replace_content_in_place(LOADED, cx);
                    editor.buffer.undo()
                })
            });

            assert!(!undone);
        }

        #[gpui::test]
        fn announces_new_text_then_commits_it_on_blur(cx: &mut TestAppContext) {
            const FORMATTED: &str = "let a = 1;\nlet b = 2;";
            let seen = events_while(cx, |editor, vcx| {
                vcx.update(|_window, cx| {
                    editor.update(cx, |editor, cx| {
                        editor.replace_content_in_place(FORMATTED, cx)
                    });
                });
                leave(vcx);
            });

            assert_eq!(
                seen,
                [
                    format!("changed:{FORMATTED}"),
                    format!("blurred:{FORMATTED}")
                ]
            );
        }

        #[gpui::test]
        fn keeps_caret_line_without_scrolling_to_it(cx: &mut TestAppContext) {
            install_presentation(cx);
            let (editor, vcx) =
                cx.add_window_view(|_window, cx| CodeEditor::new(Language::Rhai, "", cx));
            let kept = vcx.update(|_window, cx| {
                editor.update(cx, |editor, cx| {
                    editor.set_content(LOADED, cx);
                    editor.buffer.move_to(LOADED.len());
                    editor.replace_content_in_place("let a = 1;\nlet b = 2;", cx);
                    (editor.buffer.cursor(), editor.follow_caret)
                })
            });

            assert_eq!(kept, (19, false));
        }
    }

    fn mount_beside_neighbour(
        cx: &mut TestAppContext,
        compact: bool,
    ) -> (Hosted, &mut VisualTestContext) {
        let surroundings = Surroundings {
            neighbour: true,
            dialog: false,
            compact,
        };
        Hosted::mount(cx, surroundings)
    }

    mod escape {
        use super::*;

        #[gpui::test]
        fn during_composition_cancels_only_composition(cx: &mut TestAppContext) {
            let surroundings = Surroundings {
                neighbour: true,
                dialog: true,
                compact: false,
            };
            Hosted::bind_keys(cx);
            let (hosted, vcx) = Hosted::mount(cx, surroundings);
            hosted.compose(vcx, "ні");

            vcx.simulate_keystrokes(LEAVE_CHORD);

            assert_eq!(
                (hosted.content(vcx), hosted.focus_on(vcx), hosted.heard(vcx)),
                (LOADED.to_owned(), (true, false), Vec::new())
            );
        }

        #[rstest]
        #[case::to_neighbour(true, false, (false, true), &[])]
        #[case::to_shell_fallback(false, false, (true, false), &[SHELL_FALLBACK])]
        #[case::to_enclosing_dialog(true, true, (false, true), &[DISMISSED])]
        fn leaves_editor(
            #[case] neighbour: bool,
            #[case] dialog: bool,
            #[case] focus: (bool, bool),
            #[case] heard: &'static [&'static str],
        ) {
            in_test_app(move |cx| {
                Hosted::bind_keys(cx);
                let surroundings = Surroundings {
                    neighbour,
                    dialog,
                    compact: false,
                };
                let (hosted, vcx) = Hosted::mount(cx, surroundings);

                vcx.simulate_keystrokes(LEAVE_CHORD);

                assert_eq!(
                    (hosted.content(vcx), hosted.focus_on(vcx), hosted.heard(vcx)),
                    (LOADED.to_owned(), focus, heard.to_vec())
                );
            });
        }
    }

    #[gpui::test]
    fn save_chord_asks_enclosing_view_to_save_without_typing(cx: &mut TestAppContext) {
        let surroundings = Surroundings {
            neighbour: false,
            dialog: false,
            compact: false,
        };
        Hosted::bind_keys(cx);
        let (hosted, vcx) = Hosted::mount(cx, surroundings);

        vcx.simulate_keystrokes(SAVE_CHORD);

        assert_eq!(
            (hosted.content(vcx), hosted.heard(vcx)),
            (LOADED.to_owned(), vec![SAVED])
        );
    }

    #[rstest]
    #[case::one_line(1, 3.0)]
    #[case::one_under_min(2, 3.0)]
    #[case::at_min(3, 3.0)]
    #[case::one_over_min(4, 4.0)]
    #[case::one_under_max(5, 5.0)]
    #[case::at_max(6, 6.0)]
    #[case::one_over_max(7, 6.0)]
    #[case::far_over_max(40, 6.0)]
    fn field_height_shows_line_count_clamped_to_row_range(
        #[case] lines: usize,
        #[case] shown: f32,
    ) {
        in_test_app(move |cx| {
            const LINE: Pixels = px(10.0);
            let chrome = design_px(PAD_Y) + design_px(PAD_Y) + BORDER_THIN + BORDER_THIN;
            install_presentation(cx);
            let (editor, vcx) = cx.add_window_view(|_window, cx| {
                CodeEditor::new(Language::Rhai, "", cx)
                    .with_line_height(LINE)
                    .with_field_rows(3..=6)
            });

            let height = vcx.update(|_window, cx| {
                editor.update(cx, |editor, cx| {
                    editor.set_content(vec!["x"; lines].join("\n"), cx);
                    let rows = editor.field_rows.clone().unwrap_or(0..=0);
                    editor.field_height(&rows)
                })
            });

            assert_eq!(height, LINE * shown + chrome);
        });
    }

    #[rstest]
    #[case::script_editor_breaks_line(false, format!("\n{LOADED}"))]
    #[case::compact_field_keeps_text(true, LOADED.to_owned())]
    fn enter_key(#[case] compact: bool, #[case] expected: String) {
        in_test_app(move |cx| {
            Hosted::bind_keys(cx);
            let (hosted, vcx) = mount_beside_neighbour(cx, compact);

            vcx.simulate_keystrokes("enter");

            assert_eq!(
                (hosted.content(vcx), hosted.focus_on(vcx)),
                (expected, (true, false))
            );
        });
    }

    #[rstest]
    #[case::script_editor_indents("tab", false, format!("{INDENT_UNIT}{LOADED}"), (true, false))]
    #[case::compact_tab_moves_focus("tab", true, LOADED.to_owned(), (false, true))]
    #[case::compact_shift_tab_moves_focus("shift-tab", true, LOADED.to_owned(), (false, true))]
    fn tab_key(
        #[case] keys: &'static str,
        #[case] compact: bool,
        #[case] content: String,
        #[case] focus: (bool, bool),
    ) {
        in_test_app(move |cx| {
            Hosted::bind_keys(cx);
            let (hosted, vcx) = mount_beside_neighbour(cx, compact);

            vcx.simulate_keystrokes(keys);

            assert_eq!(
                (hosted.content(vcx), hosted.focus_on(vcx)),
                (content, focus)
            );
        });
    }

    mod compact_field {
        use super::*;

        const LINE: Pixels = px(10.0);

        struct Pasted {
            content: String,
            height: Pixels,
            chrome: Pixels,
        }

        fn paste_into_compact_field(cx: &mut TestAppContext, pasted: &str) -> Pasted {
            install_presentation(cx);
            let (editor, vcx) = cx.add_window_view(|_window, cx| {
                CodeEditor::new(Language::Rhai, "", cx)
                    .with_line_height(LINE)
                    .compact_field()
            });
            vcx.update(|_window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(pasted.to_owned()))
            });
            vcx.update(|window, cx| {
                editor.update(cx, |editor, cx| editor.paste(&Paste, window, cx))
            });
            vcx.run_until_parked();
            vcx.update(|_window, cx| {
                let editor = editor.read(cx);
                let rows = editor.field_rows.clone().unwrap_or(0..=0);
                let pad_y = editor.pad_y();
                Pasted {
                    content: editor.content().to_owned(),
                    height: editor.field_height(&rows),
                    chrome: pad_y + pad_y + BORDER_THIN + BORDER_THIN,
                }
            })
        }

        fn lines(count: usize) -> String {
            vec!["x"; count].join("\n")
        }

        #[rstest]
        #[case::several_lines(lines(5))]
        #[case::long_single_line("x".repeat(2_000))]
        fn paste_keeps_text_verbatim(#[case] pasted: String) {
            in_test_app(move |cx| {
                let got = paste_into_compact_field(cx, &pasted);

                assert!(
                    got.content == pasted,
                    "paste of {} chars altered",
                    pasted.len()
                );
            });
        }

        #[rstest]
        #[case::one_line(lines(1), 1.0)]
        #[case::two_lines(lines(2), 2.0)]
        #[case::at_max(lines(4), 4.0)]
        #[case::one_over_max(lines(5), 4.0)]
        #[case::far_over_max(lines(12), 4.0)]
        #[case::long_single_line("x".repeat(2_000), 4.0)]
        fn height_grows_with_rows_up_to_four(#[case] pasted: String, #[case] shown: f32) {
            in_test_app(move |cx| {
                let got = paste_into_compact_field(cx, &pasted);

                assert_eq!(got.height, LINE * shown + got.chrome);
            });
        }
    }

    #[gpui::test]
    fn theme_change_reaches_editor_on_next_render(cx: &mut TestAppContext) {
        install_presentation(cx);
        let (editor, vcx) =
            cx.add_window_view(|_window, cx| CodeEditor::new(Language::Rhai, "", cx));
        vcx.update(|_window, cx| {
            cx.set_global(crate::Presentation::new(
                crate::ThemeId::Latte,
                crate::Density::Cozy,
            ));
            editor.update(cx, |editor, cx| editor.adopt_presentation(cx));
        });

        let adopted = vcx.update(|_window, cx| {
            let palette = editor.read(cx).palette;
            (palette == cx.palette(), palette != crate::FORGE_DEFAULT)
        });

        assert_eq!(adopted, (true, true));
    }
}
