use crate::presentation::ActivePresentation;
use std::ops::Range;

use gpui::{
    AbsoluteLength, App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EventEmitter, FocusHandle, Focusable, FontStyle, GlobalElementId,
    Hsla, KeyBinding, LayoutId, PaintQuad, Pixels, Point, Rems, Rgba, ShapedLine, SharedString,
    Style, TextAlign, TextRun, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px,
    relative, size,
};

use crate::caret_blink::{CaretBlink, CaretHost, watch_focus};
use crate::focus_reveal::ReportsRevealBounds;
use crate::icons::{Icon, icon};
use crate::palette::{ForgePalette, PaletteColor, with_alpha};
use crate::text_buffer::TextBuffer;
use crate::text_drag::{DragViewport, ScrollAxis, paint_drag_tracking};
use crate::text_edit::{content_offset_for_mask, mask_graphemes, mask_offset};
use crate::text_editing::*;
use crate::tokens::{
    BORDER_THIN, FONT_SM, FONT_XS, Radius, Spacing, at_window_rem, design_rems, radius, spacing,
};

const KEY_CONTEXT: &str = "ForgeTextInput";
pub const SEARCH_FIELD_WIDTH: Rems = design_rems(240.0);
const COMPACT_LINE_HEIGHT_RATIO: f32 = 1.2;
const COMPACT_PAD_Y: Rems = design_rems(4.0);

actions!(
    forge_text_input,
    [
        Submit,
        Cancel,
        FocusNextField,
        FocusPreviousField,
        CommitFocusedField
    ]
);

pub fn bind_text_input_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some(KEY_CONTEXT)),
        KeyBinding::new("delete", Delete, Some(KEY_CONTEXT)),
        KeyBinding::new("left", Left, Some(KEY_CONTEXT)),
        KeyBinding::new("right", Right, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-left", SelectLeft, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-right", SelectRight, Some(KEY_CONTEXT)),
        KeyBinding::new("home", Home, Some(KEY_CONTEXT)),
        KeyBinding::new("end", End, Some(KEY_CONTEXT)),
        KeyBinding::new("enter", Submit, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(KEY_CONTEXT)),
        KeyBinding::new("tab", FocusNextField, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", FocusPreviousField, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-a", SelectAll, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAll, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-c", Copy, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-c", Copy, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-x", Cut, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-x", Cut, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-v", Paste, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-v", Paste, Some(KEY_CONTEXT)),
    ]);
}

#[derive(Clone, Debug)]
pub enum InputEvent {
    Changed(SharedString),
    Submitted(SharedString),
    Blurred(SharedString),
    Cancelled,
}

pub struct TextInput {
    focus_handle: FocusHandle,
    buffer: TextBuffer,
    placeholder: SharedString,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_offset: Pixels,
    drag_line_height: Pixels,
    motion: CaretMotion,
    font_size: Rems,
    read_only: bool,
    secure: bool,
    leading_icon: Option<(Icon, PaletteColor)>,
    prefix: Option<SharedString>,
    accent: Option<PaletteColor>,
    on_surface: bool,
    static_chrome: Option<(PaletteColor, Radius)>,
    border_override: Option<Rgba>,
    plain: bool,
    mono: bool,
    compact: bool,
    fixed_box: Option<(AbsoluteLength, AbsoluteLength)>,
    invalid: bool,
    caret: CaretBlink,
    committed: SharedString,
}

impl EventEmitter<InputEvent> for TextInput {}

impl CaretHost for TextInput {
    fn caret(&mut self) -> &mut CaretBlink {
        &mut self.caret
    }

    fn focus_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_on_leave(cx);
    }
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            buffer: TextBuffer::default(),
            placeholder: placeholder.into(),
            last_layout: None,
            last_bounds: None,
            scroll_offset: px(0.0),
            drag_line_height: px(0.0),
            motion: CaretMotion::default(),
            font_size: FONT_XS,
            read_only: false,
            secure: false,
            leading_icon: None,
            prefix: None,
            accent: None,
            on_surface: false,
            static_chrome: None,
            border_override: None,
            plain: false,
            mono: false,
            compact: false,
            fixed_box: None,
            invalid: false,
            caret: CaretBlink::new(),
            committed: SharedString::default(),
        }
    }

    #[must_use]
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }

    #[must_use]
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    #[must_use]
    pub fn with_font_size(mut self, size: Rems) -> Self {
        self.font_size = size;
        self
    }

    #[must_use]
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    #[must_use]
    pub fn fixed_box(
        mut self,
        height: impl Into<AbsoluteLength>,
        pad_x: impl Into<AbsoluteLength>,
    ) -> Self {
        self.fixed_box = Some((height.into(), pad_x.into()));
        self
    }

    #[must_use]
    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    #[must_use]
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    #[must_use]
    pub fn leading_icon(mut self, glyph: Icon, tint: PaletteColor) -> Self {
        self.leading_icon = Some((glyph, tint));
        self
    }

    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<SharedString>) -> Self {
        self.prefix = Some(prefix.into());
        self
    }

    #[must_use]
    pub fn accent(mut self, accent: PaletteColor) -> Self {
        self.accent = Some(accent);
        self
    }

    #[must_use]
    pub fn on_surface(mut self) -> Self {
        self.on_surface = true;
        self
    }

    #[must_use]
    pub fn static_chrome(mut self, border: PaletteColor, corner: Radius) -> Self {
        self.static_chrome = Some((border, corner));
        self
    }

    pub fn content(&self) -> &str {
        self.buffer.as_str()
    }

    pub(crate) fn set_static_chrome(&mut self, chrome: Option<(PaletteColor, Radius)>) {
        self.static_chrome = chrome;
    }

    pub(crate) fn set_border_override(&mut self, border: Option<Rgba>) {
        self.border_override = border;
    }

    pub fn set_secure(&mut self, secure: bool, cx: &mut Context<Self>) {
        if self.secure != secure {
            self.secure = secure;
            cx.notify();
        }
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.read_only != read_only {
            self.read_only = read_only;
            cx.notify();
        }
    }

    pub fn set_invalid(&mut self, invalid: bool, cx: &mut Context<Self>) {
        if self.invalid != invalid {
            self.invalid = invalid;
            cx.notify();
        }
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    pub fn set_content(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        self.committed = text.clone();
        self.buffer.reset(text.into());
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_content("", cx);
    }

    pub fn insert_at_caret(&mut self, text: &str, cx: &mut Context<Self>) {
        self.insert_text(text, cx);
    }

    pub fn restore_committed(&mut self, cx: &mut Context<Self>) {
        let committed = self.committed.clone();
        self.set_content(committed, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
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

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        self.committed = self.buffer.text().into();
        cx.emit(InputEvent::Submitted(self.committed.clone()));
    }

    fn commit_on_leave(&mut self, cx: &mut Context<Self>) {
        if self.buffer.as_str() == self.committed.as_ref() {
            return;
        }
        self.committed = self.buffer.text().into();
        cx.emit(InputEvent::Blurred(self.committed.clone()));
    }

    fn commit_focused_field(
        &mut self,
        _: &CommitFocusedField,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_on_leave(cx);
    }

    fn focus_next_field(
        &mut self,
        _: &FocusNextField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_on_leave(cx);
        window.focus_next(cx);
    }

    fn focus_previous_field(
        &mut self,
        _: &FocusPreviousField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_on_leave(cx);
        window.focus_prev(cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Cancelled);
        if self.buffer.marked_range().is_none() {
            cx.propagate();
        }
    }

    fn display_offset(&self, offset: usize) -> usize {
        if self.secure {
            mask_offset(self.buffer.as_str(), offset)
        } else {
            offset
        }
    }

    fn content_offset(&self, display_offset: usize) -> usize {
        if self.secure {
            content_offset_for_mask(self.buffer.as_str(), display_offset)
        } else {
            display_offset
        }
    }
}

impl TextEditor for TextInput {
    fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    fn buffer_mut(&mut self) -> &mut TextBuffer {
        &mut self.buffer
    }

    fn motion(&mut self) -> &mut CaretMotion {
        &mut self.motion
    }

    fn policy(&self) -> EditPolicy {
        EditPolicy {
            read_only: self.read_only,
            single_line: true,
            concealed: self.secure,
        }
    }

    fn drag_viewport(&self) -> Option<DragViewport> {
        let bounds = self.last_bounds?;
        let full_width = if self.buffer.as_str().is_empty() {
            px(0.0)
        } else {
            self.last_layout.as_ref()?.width()
        };
        Some(DragViewport {
            bounds,
            axis: ScrollAxis::Horizontal,
            scroll: self.scroll_offset,
            max_scroll: (full_width - bounds.size.width).max(px(0.0)),
            line_height: self.drag_line_height,
        })
    }

    fn set_drag_scroll(&mut self, scroll: Pixels) {
        self.scroll_offset = scroll;
    }

    fn offset_for_position(&self, position: Point<Pixels>) -> usize {
        if self.buffer.as_str().is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.buffer.as_str().len();
        }
        self.content_offset(
            line.closest_index_for_x(position.x - bounds.left() + self.scroll_offset),
        )
    }

    fn offset_for_input_point(&self, point: Point<Pixels>) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let line = self.last_layout.as_ref()?;
        let index = line.index_for_x(point.x - line_point.x + self.scroll_offset)?;
        Some(self.content_offset(index))
    }

    fn bounds_for_offsets(
        &self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let origin_x = element_bounds.left() - self.scroll_offset;
        Some(Bounds::from_corners(
            point(
                origin_x + line.x_for_index(self.display_offset(range.start)),
                element_bounds.top(),
            ),
            point(
                origin_x + line.x_for_index(self.display_offset(range.end)),
                element_bounds.bottom(),
            ),
        ))
    }
}

forward_input_handler!(TextInput);

pub fn search_input(
    placeholder: impl Into<SharedString>,
    cx: &mut Context<TextInput>,
) -> TextInput {
    TextInput::new(placeholder, cx)
        .leading_icon(Icon::Search, |palette| palette.text_muted)
        .static_chrome(|palette| palette.border_regular, Radius::Sm)
}

pub(crate) fn search_input_on_surface(
    placeholder: impl Into<SharedString>,
    cx: &mut Context<TextInput>,
) -> TextInput {
    search_input(placeholder, cx).on_surface()
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_offset: Pixels,
}

fn composition_runs(
    run: TextRun,
    text_len: usize,
    marked_range: Option<&Range<usize>>,
) -> Vec<TextRun> {
    if let Some(marked_range) = marked_range {
        vec![
            TextRun {
                len: marked_range.start,
                ..run.clone()
            },
            TextRun {
                len: marked_range.end - marked_range.start,
                underline: Some(UnderlineStyle {
                    color: Some(run.color),
                    thickness: COMPOSITION_UNDERLINE,
                    wavy: false,
                }),
                ..run.clone()
            },
            TextRun {
                len: text_len - marked_range.end,
                ..run
            },
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect()
    } else {
        vec![run]
    }
}

fn clamped_scroll(
    mut scroll_offset: Pixels,
    cursor_x: Pixels,
    full_width: Pixels,
    width: Pixels,
) -> Pixels {
    if cursor_x - scroll_offset > width {
        scroll_offset = cursor_x - width;
    }
    if cursor_x - scroll_offset < px(0.0) {
        scroll_offset = cursor_x;
    }
    if scroll_offset < px(0.0) {
        scroll_offset = px(0.0);
    }
    let max_scroll = full_width - width;
    if max_scroll > px(0.0) && scroll_offset > max_scroll {
        scroll_offset = max_scroll;
    } else if max_scroll <= px(0.0) {
        scroll_offset = px(0.0);
    }
    scroll_offset
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = SharedString::from(input.buffer.text());
        let selected_range = input.buffer.selected_range().clone();
        let cursor = input.cursor_offset();
        let palette = cx.palette();
        let secure = input.secure;
        let style = window.text_style();

        let (display_text, text_color): (SharedString, Hsla) = if content.is_empty() {
            (input.placeholder.clone(), palette.text_faint.into())
        } else if secure {
            (SharedString::from(mask_graphemes(&content)), style.color)
        } else {
            (content.clone(), style.color)
        };

        let display_index = |offset: usize| input.display_offset(offset);

        let mut font = style.font();
        if content.is_empty() {
            font.style = FontStyle::Italic;
        }
        let run = TextRun {
            len: display_text.len(),
            font,
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let marked_range = input.buffer.marked_range().filter(|_| !secure);
        let runs = composition_runs(run, display_text.len(), marked_range);

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text.clone(), font_size, &runs, None);

        let cursor_x = line.x_for_index(display_index(cursor));
        let full_width = line.x_for_index(display_text.len());
        let width = bounds.size.width;

        let scroll_offset = clamped_scroll(input.scroll_offset, cursor_x, full_width, width);

        let origin_x = bounds.left() - scroll_offset;
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(origin_x + cursor_x, bounds.top()),
                        size(CARET_WIDTH, bounds.bottom() - bounds.top()),
                    ),
                    palette.text_primary,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            origin_x + line.x_for_index(display_index(selected_range.start)),
                            bounds.top(),
                        ),
                        point(
                            origin_x + line.x_for_index(display_index(selected_range.end)),
                            bounds.bottom(),
                        ),
                    ),
                    with_alpha(palette.brand, SELECTION_ALPHA),
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
            scroll_offset,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if self.input.read(cx).motion.drag_selecting {
            paint_drag_tracking(&self.input, window);
        }
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let scroll_offset = prepaint.scroll_offset;
        let Some(line) = prepaint.line.take() else {
            return;
        };
        let origin = point(bounds.left() - scroll_offset, bounds.top());
        if let Err(error) = line.paint(
            origin,
            window.line_height(),
            TextAlign::Left,
            None,
            window,
            cx,
        ) {
            tracing::debug!(%error, "text input line could not be painted");
        }

        if focus_handle.is_focused(window)
            && self.input.read(cx).caret.is_lit()
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }

        self.input.update(cx, |input, _cx| {
            input.drag_line_height = at_window_rem(input.font_size, window) * LINE_HEIGHT_RATIO;
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_offset = scroll_offset;
        });
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    fn border_tone(
        &self,
        focused: bool,
        accent: Option<Rgba>,
        palette: &ForgePalette,
    ) -> (Rgba, Radius) {
        let (border_color, corner) = match self.static_chrome {
            Some((border, corner)) => (border(palette), corner),
            None => {
                let border = if self.read_only {
                    palette.disabled
                } else if focused {
                    accent.unwrap_or(palette.border_active)
                } else {
                    palette.border_input
                };
                (border, Radius::Md)
            }
        };
        let border_color = self.border_override.unwrap_or(border_color);
        if self.invalid {
            (palette.danger, corner)
        } else {
            (border_color, corner)
        }
    }

    fn text_tone(&self, accent: Option<Rgba>, palette: &ForgePalette) -> Rgba {
        if self.read_only {
            palette.text_muted
        } else if let Some(accent) = accent {
            accent
        } else {
            palette.text_primary
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let focus = self.focus_handle.clone();
        watch_focus(self, &focus, window, cx);
        let focused = focus.is_focused(window);
        let palette = cx.palette();
        let accent = self.accent.map(|accent| accent(&palette));
        let (border_color, corner) = self.border_tone(focused, accent, &palette);
        let text_color = self.text_tone(accent, &palette);
        let surface = if self.on_surface {
            palette.elevated
        } else {
            palette.shell
        };

        let field = div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::focus_next_field))
            .on_action(cx.listener(Self::focus_previous_field))
            .on_action(cx.listener(Self::commit_focused_field))
            .on_action(cx.listener(Self::paste))
            .reports_reveal_bounds();
        let mut field = with_editing_actions(field, cx)
            .w_full()
            .flex()
            .items_center()
            .overflow_hidden();
        if !self.plain {
            let py: AbsoluteLength = if self.compact {
                COMPACT_PAD_Y.into()
            } else {
                spacing(Spacing::Xs, density).into()
            };
            field = match self.fixed_box {
                Some((height, pad_x)) => field.h(height).px(pad_x),
                None => field.px(spacing(Spacing::Sm, density)).py(py),
            };
            field = field
                .bg(surface)
                .border(BORDER_THIN)
                .border_color(border_color)
                .rounded(radius(corner));
        }
        let font_family = if self.mono {
            cx.mono_family()
        } else {
            cx.body_family()
        };
        let mut field = field
            .font_family(font_family)
            .text_size(self.font_size)
            .text_color(text_color)
            .line_height(
                self.font_size
                    * if self.compact {
                        COMPACT_LINE_HEIGHT_RATIO
                    } else {
                        LINE_HEIGHT_RATIO
                    },
            );

        let content = div()
            .flex_1()
            .overflow_hidden()
            .child(TextElement { input: cx.entity() });
        if self.leading_icon.is_none() && self.prefix.is_none() {
            return field.child(content);
        }
        field = field.gap(spacing(Spacing::Xs, density));
        if let Some((glyph, tint)) = self.leading_icon {
            field = field.child(icon(glyph, FONT_SM, tint(&palette)));
        }
        if let Some(prefix) = self.prefix.clone() {
            field = field.child(
                div()
                    .flex_none()
                    .font_family(cx.mono_family())
                    .text_size(self.font_size)
                    .text_color(palette.text_faint)
                    .child(prefix),
            );
        }
        field.child(content)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::test_support::{in_test_app, install_presentation};

    type Edit = fn(&mut TextInput, &mut Window, &mut Context<TextInput>);

    fn with_input<R>(
        cx: &mut gpui::TestAppContext,
        content: &str,
        f: impl FnOnce(&mut TextInput, &mut Window, &mut Context<TextInput>) -> R,
    ) -> R {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| TextInput::new("placeholder", cx));
        window
            .update(cx, |input, window, cx| {
                input.set_content(content.to_string(), cx);
                f(input, window, cx)
            })
            .unwrap()
    }

    fn content_after(
        cx: &mut gpui::TestAppContext,
        build: impl FnOnce(&mut Context<TextInput>) -> TextInput,
        seed: &str,
        edit: Edit,
    ) -> String {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| build(cx));
        window
            .update(cx, |input, window, cx| {
                input.set_content(seed.to_owned(), cx);
                edit(input, window, cx);
                input.content().to_owned()
            })
            .unwrap()
    }

    mod read_only {
        use super::*;

        #[rstest]
        #[case::insert_at_caret(|input: &mut TextInput, _window: &mut Window, cx: &mut Context<TextInput>| {
            input.insert_at_caret("%user%", cx)
        })]
        #[case::typing(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.replace_text_in_range(None, "x", window, cx)
        })]
        #[case::compose(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.replace_and_mark_text_in_range(None, "x", None, window, cx)
        })]
        #[case::backspace(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.end(&End, window, cx);
            input.backspace(&Backspace, window, cx)
        })]
        #[case::delete(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.home(&Home, window, cx);
            input.delete(&Delete, window, cx)
        })]
        #[case::cut(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.select_all(&SelectAll, window, cx);
            input.cut(&Cut, window, cx)
        })]
        #[case::paste(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            cx.write_to_clipboard(ClipboardItem::new_string("x".to_owned()));
            input.paste(&Paste, window, cx)
        })]
        fn ignores_edit(#[case] edit: Edit) {
            in_test_app(move |cx| {
                let content = content_after(
                    cx,
                    |cx| TextInput::new("placeholder", cx).read_only(true),
                    "alice",
                    edit,
                );

                assert_eq!(content, "alice");
            });
        }

        #[gpui::test]
        fn locking_blocks_undo_of_earlier_edit(cx: &mut gpui::TestAppContext) {
            let content = with_input(cx, "alice", |input, window, cx| {
                input.replace_text_in_range(None, "!", window, cx);
                input.set_read_only(true, cx);
                input.undo(&Undo, window, cx);
                input.content().to_owned()
            });

            assert_eq!(content, "alice!");
        }
    }

    mod grapheme {
        use super::*;

        #[rstest]
        #[case::emoji_after_letter("a😀", "a")]
        #[case::accented_letter("café", "caf")]
        #[case::flag("🇺🇦", "")]
        #[case::joined_family("👨‍👩‍👧", "")]
        fn backspace_deletes_whole_previous_cluster(
            #[case] before: &'static str,
            #[case] after: &'static str,
        ) {
            in_test_app(move |cx| {
                let content = with_input(cx, before, |input, window, cx| {
                    input.backspace(&Backspace, window, cx);
                    input.content().to_string()
                });

                assert_eq!(content, after);
            });
        }

        #[rstest]
        #[case::emoji("😀a", "a")]
        #[case::flag("🇺🇦b", "b")]
        #[case::joined_family("👨‍👩‍👧z", "z")]
        fn delete_removes_whole_next_cluster(
            #[case] before: &'static str,
            #[case] after: &'static str,
        ) {
            in_test_app(move |cx| {
                let content = with_input(cx, before, |input, window, cx| {
                    input.home(&Home, window, cx);
                    input.delete(&Delete, window, cx);
                    input.content().to_string()
                });

                assert_eq!(content, after);
            });
        }

        #[rstest]
        #[case::left(
            |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| input.end(&End, window, cx),
            |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| input.left(&Left, window, cx),
            [5, 1, 0]
        )]
        #[case::right(
            |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| input.home(&Home, window, cx),
            |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| input.right(&Right, window, cx),
            [1, 5, 6]
        )]
        fn cursor_steps_one_cluster(
            #[case] start: Edit,
            #[case] step: Edit,
            #[case] expected: [usize; 3],
        ) {
            in_test_app(move |cx| {
                let stops = with_input(cx, "a😀b", |input, window, cx| {
                    start(input, window, cx);
                    [(); 3].map(|()| {
                        step(input, window, cx);
                        input.cursor_offset()
                    })
                });

                assert_eq!(stops, expected);
            });
        }
    }

    #[gpui::test]
    fn typing_inserts_at_cursor_advancing_it(cx: &mut gpui::TestAppContext) {
        let typed = with_input(cx, "helo", |input, window, cx| {
            input.home(&Home, window, cx);
            input.right(&Right, window, cx);
            input.right(&Right, window, cx);
            input.replace_text_in_range(None, "l", window, cx);
            (input.content().to_string(), input.cursor_offset())
        });

        assert_eq!(typed, ("hello".to_string(), 3));
    }

    #[gpui::test]
    fn typing_over_select_all_replaces_entire_content(cx: &mut gpui::TestAppContext) {
        let content = with_input(cx, "hello world", |input, window, cx| {
            input.select_all(&SelectAll, window, cx);
            input.replace_text_in_range(None, "X", window, cx);
            input.content().to_string()
        });

        assert_eq!(content, "X");
    }

    #[gpui::test]
    fn backspace_with_selection_deletes_exactly_selection(cx: &mut gpui::TestAppContext) {
        let content = with_input(cx, "hello", |input, window, cx| {
            input.home(&Home, window, cx);
            for _ in 0..3 {
                input.select_right(&SelectRight, window, cx);
            }
            input.backspace(&Backspace, window, cx);
            input.content().to_string()
        });

        assert_eq!(content, "lo");
    }

    mod delete_announcement {
        use super::*;

        fn announced_after(
            cx: &mut gpui::TestAppContext,
            content: &str,
            edit: Edit,
        ) -> (String, Vec<String>) {
            install_presentation(cx);
            let window = cx.add_window(|_window, cx| TextInput::new("placeholder", cx));
            let input = window.root(cx).unwrap();
            window
                .update(cx, |input, _window, cx| {
                    input.set_content(content.to_string(), cx)
                })
                .unwrap();
            let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let sink = std::rc::Rc::clone(&heard);
            let _subscription = cx.update(|cx| {
                cx.subscribe(&input, move |_, event: &InputEvent, _| {
                    if let InputEvent::Changed(text) = event {
                        sink.borrow_mut().push(text.to_string());
                    }
                })
            });
            let edited = window
                .update(cx, |input, window, cx| {
                    edit(input, window, cx);
                    input.content().to_string()
                })
                .unwrap();
            let announced = heard.borrow().clone();
            (edited, announced)
        }

        #[rstest]
        #[case::backspace_at_start("hi", |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.home(&Home, window, cx);
            input.backspace(&Backspace, window, cx);
        })]
        #[case::delete_at_end("hi", |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.end(&End, window, cx);
            input.delete(&Delete, window, cx);
        })]
        #[case::backspace_on_empty_text("", |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.backspace(&Backspace, window, cx);
        })]
        fn past_either_end_changes_nothing(#[case] content: &'static str, #[case] edit: Edit) {
            in_test_app(move |cx| {
                let (edited, announced) = announced_after(cx, content, edit);

                assert_eq!(
                    (edited.as_str(), announced),
                    (content, Vec::<String>::new())
                );
            });
        }

        #[rstest]
        #[case::backspace_at_end("h", |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.end(&End, window, cx);
            input.backspace(&Backspace, window, cx);
        })]
        #[case::delete_at_start("i", |input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
            input.home(&Home, window, cx);
            input.delete(&Delete, window, cx);
        })]
        fn inside_text_announces_remainder(#[case] left: &'static str, #[case] edit: Edit) {
            in_test_app(move |cx| {
                let (_, announced) = announced_after(cx, "hi", edit);

                assert_eq!(announced, vec![left.to_string()]);
            });
        }
    }

    #[rstest]
    #[case::start(0, 0)]
    #[case::before_emoji(1, 1)]
    #[case::after_emoji(5, 3)]
    #[case::end(6, 4)]
    fn utf16_offsets_map_across_astral_plane(#[case] byte: usize, #[case] utf16: usize) {
        in_test_app(move |cx| {
            let mapped = with_input(cx, "a😀b", |input, _window, _cx| {
                (input.offset_to_utf16(byte), input.offset_from_utf16(utf16))
            });

            assert_eq!(mapped, (utf16, byte));
        });
    }

    const SEED: &str = "amy";
    const TYPED: &str = "!";

    struct Commits {
        seen: Vec<String>,
        _sub: gpui::Subscription,
    }

    fn commit_label(event: &InputEvent) -> Option<String> {
        match event {
            InputEvent::Submitted(text) => Some(format!("submitted:{text}")),
            InputEvent::Blurred(text) => Some(format!("blurred:{text}")),
            InputEvent::Cancelled => Some("cancelled".to_owned()),
            InputEvent::Changed(_) => None,
        }
    }

    fn type_more(input: &Entity<TextInput>, vcx: &mut gpui::VisualTestContext) {
        vcx.update(|window, cx| {
            input.update(cx, |field, cx| {
                field.replace_text_in_range(None, TYPED, window, cx);
            });
        });
    }

    fn press(vcx: &mut gpui::VisualTestContext, keys: &str) {
        vcx.update(|_window, cx| bind_text_input_keys(cx));
        vcx.simulate_keystrokes(keys);
        vcx.run_until_parked();
    }

    mod commit {
        use super::*;

        fn commits_while(
            cx: &mut gpui::TestAppContext,
            act: impl FnOnce(&Entity<TextInput>, &mut gpui::VisualTestContext),
        ) -> Vec<String> {
            install_presentation(cx);
            let (input, vcx) = cx.add_window_view(|_window, cx| TextInput::new("placeholder", cx));
            vcx.update(|window, _cx| window.activate_window());
            let commits = vcx.update(|_window, cx| {
                cx.new(|cx| Commits {
                    seen: Vec::new(),
                    _sub: cx.subscribe(&input, |this: &mut Commits, _field, event, _cx| {
                        if let Some(label) = commit_label(event) {
                            this.seen.push(label);
                        }
                    }),
                })
            });
            vcx.update(|_window, cx| input.update(cx, |field, cx| field.set_content(SEED, cx)));
            vcx.update(|window, cx| input.update(cx, |field, cx| field.focus(window, cx)));
            vcx.run_until_parked();

            act(&input, vcx);
            vcx.run_until_parked();

            vcx.update(|_window, cx| commits.read(cx).seen.clone())
        }

        fn leave(vcx: &mut gpui::VisualTestContext) {
            vcx.update(|window, cx| window.blur(cx));
            vcx.run_until_parked();
        }

        #[gpui::test]
        fn unedited_field_stays_silent_when_focus_leaves(cx: &mut gpui::TestAppContext) {
            let seen = commits_while(cx, |_input, vcx| leave(vcx));

            assert_eq!(seen, Vec::<String>::new());
        }

        #[gpui::test]
        fn edited_field_commits_once_across_refocus(cx: &mut gpui::TestAppContext) {
            let seen = commits_while(cx, |input, vcx| {
                type_more(input, vcx);
                leave(vcx);
                vcx.update(|window, cx| input.update(cx, |field, cx| field.focus(window, cx)));
                vcx.run_until_parked();
                leave(vcx);
            });

            assert_eq!(seen, ["blurred:amy!"]);
        }

        #[gpui::test]
        fn enter_silences_following_blur(cx: &mut gpui::TestAppContext) {
            let seen = commits_while(cx, |input, vcx| {
                type_more(input, vcx);
                vcx.update(|window, cx| {
                    input.update(cx, |field, cx| field.submit(&Submit, window, cx));
                });
                leave(vcx);
            });

            assert_eq!(seen, ["submitted:amy!"]);
        }

        #[gpui::test]
        fn set_content_moves_baseline_so_installed_text_never_commits(
            cx: &mut gpui::TestAppContext,
        ) {
            let seen = commits_while(cx, |input, vcx| {
                type_more(input, vcx);
                vcx.update(|_window, cx| {
                    input.update(cx, |field, cx| field.set_content("alan", cx))
                });
                leave(vcx);
            });

            assert_eq!(seen, Vec::<String>::new());
        }

        #[gpui::test]
        fn restore_committed_puts_back_last_commit(cx: &mut gpui::TestAppContext) {
            let mut restored = String::new();
            commits_while(cx, |input, vcx| {
                type_more(input, vcx);
                vcx.update(|_window, cx| input.update(cx, |field, cx| field.restore_committed(cx)));
                restored = vcx.update(|_window, cx| input.read(cx).content().to_string());
            });

            assert_eq!(restored, SEED);
        }

        #[gpui::test]
        fn restore_committed_raises_no_commit(cx: &mut gpui::TestAppContext) {
            let seen = commits_while(cx, |input, vcx| {
                type_more(input, vcx);
                vcx.update(|_window, cx| input.update(cx, |field, cx| field.restore_committed(cx)));
                leave(vcx);
            });

            assert_eq!(seen, Vec::<String>::new());
        }

        #[rstest]
        #[case::tab("tab")]
        #[case::shift_tab("shift-tab")]
        fn focus_key_commits_edited_sole_tab_stop(#[case] key: &'static str) {
            in_test_app(move |cx| {
                let seen = commits_while(cx, |input, vcx| {
                    type_more(input, vcx);
                    press(vcx, key);
                    leave(vcx);
                });

                assert_eq!(seen, ["blurred:amy!"]);
            });
        }
    }

    mod focus_walk {
        use super::*;

        struct TwoFields {
            first: Entity<TextInput>,
            second: Entity<TextInput>,
        }

        impl Render for TwoFields {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().child(self.first.clone()).child(self.second.clone())
            }
        }

        struct FocusWalk {
            first_commits: Vec<String>,
            focused_first: Vec<bool>,
        }

        fn walk_two_fields(
            cx: &mut gpui::TestAppContext,
            edit_first: bool,
            keys: &[&str],
        ) -> FocusWalk {
            install_presentation(cx);
            let (form, vcx) = cx.add_window_view(|_window, cx| TwoFields {
                first: cx.new(|cx| TextInput::new("first", cx)),
                second: cx.new(|cx| TextInput::new("second", cx)),
            });
            vcx.update(|window, _cx| window.activate_window());
            let (first, second) = vcx
                .update(|_window, cx| (form.read(cx).first.clone(), form.read(cx).second.clone()));
            let commits = vcx.update(|_window, cx| {
                cx.new(|cx| Commits {
                    seen: Vec::new(),
                    _sub: cx.subscribe(&first, |this: &mut Commits, _field, event, _cx| {
                        if let Some(label) = commit_label(event) {
                            this.seen.push(label);
                        }
                    }),
                })
            });
            vcx.update(|_window, cx| first.update(cx, |field, cx| field.set_content(SEED, cx)));
            vcx.update(|window, cx| first.update(cx, |field, cx| field.focus(window, cx)));
            vcx.run_until_parked();
            if edit_first {
                type_more(&first, vcx);
            }

            let mut focused_first = Vec::new();
            for key in keys {
                press(vcx, key);
                let (on_first, on_second) = vcx.update(|window, cx| {
                    (
                        first.read(cx).focus_handle(cx).is_focused(window),
                        second.read(cx).focus_handle(cx).is_focused(window),
                    )
                });
                assert_ne!(
                    on_first, on_second,
                    "exactly one field holds focus after {key}"
                );
                focused_first.push(on_first);
            }
            FocusWalk {
                first_commits: vcx.update(|_window, cx| commits.read(cx).seen.clone()),
                focused_first,
            }
        }

        #[rstest]
        #[case::tab_to_second(&["tab"], &[false])]
        #[case::shift_tab_back_to_first(&["tab", "shift-tab"], &[false, true])]
        fn moves_focus_between_fields(
            #[case] keys: &'static [&'static str],
            #[case] expected: &'static [bool],
        ) {
            in_test_app(move |cx| {
                let walk = walk_two_fields(cx, false, keys);

                assert_eq!(walk.focused_first, expected);
            });
        }

        #[gpui::test]
        fn tab_away_commits_edit_once_across_round_trips(cx: &mut gpui::TestAppContext) {
            let walk = walk_two_fields(cx, true, &["tab", "shift-tab", "tab"]);

            assert_eq!(walk.first_commits, ["blurred:amy!"]);
        }

        #[gpui::test]
        fn tab_away_from_unedited_field_emits_nothing(cx: &mut gpui::TestAppContext) {
            let walk = walk_two_fields(cx, false, &["tab"]);

            assert_eq!(walk.first_commits, Vec::<String>::new());
        }
    }

    mod insert_at_caret {
        use super::*;

        #[gpui::test]
        fn replaces_open_composition(cx: &mut gpui::TestAppContext) {
            let content = with_input(cx, "hello", |input, window, cx| {
                input.replace_and_mark_text_in_range(None, "ж", None, window, cx);
                input.insert_at_caret("%x%", cx);
                input.content().to_string()
            });

            assert_eq!(content, "hello%x%");
        }

        #[gpui::test]
        fn announces_new_content(cx: &mut gpui::TestAppContext) {
            install_presentation(cx);
            let window = cx.add_window(|_window, cx| TextInput::new("placeholder", cx));
            let input = window.root(cx).unwrap();
            let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let sink = std::rc::Rc::clone(&heard);
            let _subscription = cx.update(|cx| {
                cx.subscribe(&input, move |_, event: &InputEvent, _| {
                    if let InputEvent::Changed(text) = event {
                        sink.borrow_mut().push(text.to_string());
                    }
                })
            });

            window
                .update(cx, |input, _window, cx| input.insert_at_caret("%x%", cx))
                .unwrap();

            assert_eq!(*heard.borrow(), vec!["%x%".to_string()]);
        }
    }

    #[rstest]
    #[case::insert_at_caret(|input: &mut TextInput, _window: &mut Window, cx: &mut Context<TextInput>| {
        input.insert_at_caret("a\nb\n", cx)
    })]
    #[case::paste(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| {
        cx.write_to_clipboard(ClipboardItem::new_string("a\nb\n".to_owned()));
        input.paste(&Paste, window, cx)
    })]
    fn inserted_newlines_flatten_into_spaces(#[case] insert: Edit) {
        in_test_app(move |cx| {
            let content = with_input(cx, "", |input, window, cx| {
                insert(input, window, cx);
                input.content().to_string()
            });

            assert_eq!(content, "a b ");
        });
    }

    type Take = fn(&mut TextInput, &mut Window, &mut Context<TextInput>);

    fn clipboard_after_take(
        cx: &mut gpui::TestAppContext,
        secure: bool,
        take: Take,
    ) -> (String, String) {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| TextInput::new("placeholder", cx).secure(secure));
        window
            .update(cx, |input, window, cx| {
                input.set_content("hunter2", cx);
                cx.write_to_clipboard(ClipboardItem::new_string("untouched".to_owned()));
                input.select_all(&SelectAll, window, cx);
                take(input, window, cx);
                let pasted = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                (pasted, input.content().to_owned())
            })
            .unwrap()
    }

    #[rstest]
    #[case::copy(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| input.copy(&Copy, window, cx), "hunter2")]
    #[case::cut(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| input.cut(&Cut, window, cx), "")]
    fn taking_selection_puts_it_on_clipboard(#[case] take: Take, #[case] content: &'static str) {
        in_test_app(move |cx| {
            assert_eq!(
                clipboard_after_take(cx, false, take),
                ("hunter2".to_owned(), content.to_owned())
            );
        });
    }

    mod secure {
        use super::*;

        fn with_secure_input<R>(
            cx: &mut gpui::TestAppContext,
            f: impl FnOnce(&mut TextInput, &mut Window, &mut Context<TextInput>) -> R,
        ) -> R {
            install_presentation(cx);
            let window =
                cx.add_window(|_window, cx| TextInput::new("placeholder", cx).secure(true));
            window
                .update(cx, |input, window, cx| {
                    input.set_content("pa\u{1F600}ss", cx);
                    f(input, window, cx)
                })
                .unwrap()
        }

        #[rstest]
        #[case::copy(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| input.copy(&Copy, window, cx), "hunter2")]
        #[case::cut(|input: &mut TextInput, window: &mut Window, cx: &mut Context<TextInput>| input.cut(&Cut, window, cx), "")]
        fn taking_selection_leaves_clipboard_untouched(
            #[case] take: Take,
            #[case] content: &'static str,
        ) {
            in_test_app(move |cx| {
                assert_eq!(
                    clipboard_after_take(cx, true, take),
                    ("untouched".to_owned(), content.to_owned())
                );
            });
        }

        #[rstest]
        #[case::whole_text(0..6)]
        #[case::inside_text(1..2)]
        #[case::past_text(9..12)]
        fn reveals_no_text_to_input_method(#[case] range: Range<usize>) {
            in_test_app(move |cx| {
                let read = with_secure_input(cx, |input, window, cx| {
                    let mut actual = None;
                    let text = input.text_for_range(range, &mut actual, window, cx);
                    (text, actual)
                });

                assert_eq!(read, (None, None));
            });
        }

        #[gpui::test]
        fn ignores_composition(cx: &mut gpui::TestAppContext) {
            let after_compose = with_secure_input(cx, |input, window, cx| {
                input.replace_and_mark_text_in_range(None, "\u{304B}", Some(1..1), window, cx);
                (
                    input.content().to_owned(),
                    input.marked_text_range(window, cx).is_some(),
                )
            });

            assert_eq!(after_compose, ("pa\u{1F600}ss".to_owned(), false));
        }

        #[gpui::test]
        fn accepts_committed_text(cx: &mut gpui::TestAppContext) {
            let content = with_secure_input(cx, |input, window, cx| {
                input.replace_and_mark_text_in_range(None, "\u{304B}", Some(1..1), window, cx);
                input.unmark_text(window, cx);
                input.replace_text_in_range(None, "x", window, cx);
                input.content().to_owned()
            });

            assert_eq!(content, "pa\u{1F600}ssx");
        }
    }
}
