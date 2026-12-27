use crate::presentation::ActivePresentation;
use std::ops::Range;

use gpui::{
    AbsoluteLength, App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EventEmitter, FocusHandle, Focusable, FontStyle, FontWeight,
    GlobalElementId, Hsla, LayoutId, PaintQuad, Pixels, Point, Rems, ScrollEvent, SharedString,
    Style, TextAlign, TextRun, UnderlineStyle, Window, WrappedLine, div, fill, point, prelude::*,
    px, relative, size,
};

use crate::caret_blink::{CaretBlink, CaretHost, watch_focus};
use crate::palette::{ForgePalette, PaletteColor, with_alpha};
use crate::text_buffer::{EditKind, TextBuffer};
use crate::text_drag::{DragViewport, ScrollAxis, paint_drag_tracking};
use crate::text_editing::*;
use crate::text_input::InputEvent;
use crate::tokens::{BORDER_THIN, FONT_XS, Radius, Spacing, design_rems, radius, spacing};

const KEY_CONTEXT: &str = "ForgeTextArea";

const DEFAULT_AREA_HEIGHT: Rems = design_rems(130.0);

pub fn bind_text_area_keys(cx: &mut App) {
    cx.bind_keys(editing_key_bindings(KEY_CONTEXT));
}

const PARAGRAPH_BREAK_BYTES: usize = '\n'.len_utf8();

#[derive(Clone)]
pub struct TextTint {
    pub range: Range<usize>,
    pub color: PaletteColor,
    pub weight: Option<FontWeight>,
}

struct AreaLayout {
    lines: Vec<WrappedLine>,
    para_tops: Vec<Pixels>,
    para_byte_starts: Vec<usize>,
    line_height: Pixels,
    total_height: Pixels,
}

impl AreaLayout {
    fn from_lines(lines: Vec<WrappedLine>, line_height: Pixels) -> Self {
        let mut para_tops = Vec::with_capacity(lines.len());
        let mut para_byte_starts = Vec::with_capacity(lines.len());
        let mut y = px(0.0);
        let mut byte = 0usize;
        for line in &lines {
            para_tops.push(y);
            para_byte_starts.push(byte);
            y += line.size(line_height).height;
            byte += line.len() + PARAGRAPH_BREAK_BYTES;
        }
        Self {
            lines,
            para_tops,
            para_byte_starts,
            line_height,
            total_height: y,
        }
    }

    fn clamped_scroll(
        &self,
        mut scroll_offset: Pixels,
        followed_caret: Option<Point<Pixels>>,
        view_h: Pixels,
    ) -> Pixels {
        if let Some(caret) = followed_caret {
            if caret.y - scroll_offset < px(0.0) {
                scroll_offset = caret.y;
            }
            if caret.y + self.line_height - scroll_offset > view_h {
                scroll_offset = caret.y + self.line_height - view_h;
            }
        }
        if scroll_offset < px(0.0) {
            scroll_offset = px(0.0);
        }
        let max_scroll = self.total_height - view_h;
        if max_scroll > px(0.0) {
            if scroll_offset > max_scroll {
                scroll_offset = max_scroll;
            }
        } else {
            scroll_offset = px(0.0);
        }
        scroll_offset
    }

    fn point_for_offset(&self, offset: usize) -> Option<Point<Pixels>> {
        for i in (0..self.lines.len()).rev() {
            let start = self.para_byte_starts[i];
            if offset >= start {
                let local = (offset - start).min(self.lines[i].len());
                let inner = self.lines[i].position_for_index(local, self.line_height)?;
                return Some(point(inner.x, self.para_tops[i] + inner.y));
            }
        }
        None
    }

    fn offset_for_point(&self, p: Point<Pixels>) -> usize {
        for i in (0..self.lines.len()).rev() {
            if p.y >= self.para_tops[i] {
                let local_point = point(p.x, p.y - self.para_tops[i]);
                let idx = self.lines[i]
                    .closest_index_for_position(local_point, self.line_height)
                    .unwrap_or_else(|clamped| clamped);
                return self.para_byte_starts[i] + idx.min(self.lines[i].len());
            }
        }
        0
    }
}

pub struct TextArea {
    focus_handle: FocusHandle,
    buffer: TextBuffer,
    placeholder: SharedString,
    last_layout: Option<AreaLayout>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_offset: Pixels,
    motion: CaretMotion,
    font_size: Rems,
    mono: bool,
    height: AbsoluteLength,
    on_surface: bool,
    follow_caret: bool,
    caret: CaretBlink,
    invalid: bool,
    read_only: bool,
    plain: bool,
    line_height: AbsoluteLength,
    tints: Vec<TextTint>,
}

impl EventEmitter<InputEvent> for TextArea {}

impl CaretHost for TextArea {
    fn caret(&mut self) -> &mut CaretBlink {
        &mut self.caret
    }
}

impl TextArea {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            buffer: TextBuffer::default(),
            placeholder: placeholder.into(),
            last_layout: None,
            last_bounds: None,
            scroll_offset: px(0.0),
            motion: CaretMotion::default(),
            font_size: FONT_XS,
            mono: false,
            height: DEFAULT_AREA_HEIGHT.into(),
            on_surface: false,
            follow_caret: true,
            caret: CaretBlink::new(),
            invalid: false,
            read_only: false,
            plain: false,
            line_height: (FONT_XS * LINE_HEIGHT_RATIO).into(),
            tints: Vec::new(),
        }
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
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    #[must_use]
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }

    #[must_use]
    pub fn with_height(mut self, height: impl Into<AbsoluteLength>) -> Self {
        self.height = height.into();
        self
    }

    #[must_use]
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    #[must_use]
    pub fn on_surface(mut self) -> Self {
        self.on_surface = true;
        self
    }

    pub fn content(&self) -> &str {
        self.buffer.as_str()
    }

    pub fn set_invalid(&mut self, invalid: bool, cx: &mut Context<Self>) {
        if self.invalid != invalid {
            self.invalid = invalid;
            cx.notify();
        }
    }

    pub fn set_height(&mut self, height: impl Into<AbsoluteLength>, cx: &mut Context<Self>) {
        let height = height.into();
        if self.height != height {
            self.height = height;
            cx.notify();
        }
    }

    pub fn set_content(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.scroll_offset = px(0.0);
        self.set_tinted_content(text, Vec::new(), cx);
    }

    pub fn set_tinted_content(
        &mut self,
        text: impl Into<SharedString>,
        tints: Vec<TextTint>,
        cx: &mut Context<Self>,
    ) {
        self.buffer.reset(text.into().into());
        self.tints = tints;
        self.motion.goal_x = None;
        self.follow_caret = false;
        cx.notify();
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.scroll_offset = Pixels::MAX;
        self.follow_caret = false;
        cx.notify();
    }

    pub fn is_near_end(&self, slack: Pixels) -> bool {
        self.max_scroll() - self.scroll_offset <= slack
    }

    pub fn selection_in_progress(&self) -> bool {
        self.motion.drag_selecting || !self.buffer.selected_range().is_empty()
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_content("", cx);
    }

    pub fn insert_at_caret(&mut self, text: &str, cx: &mut Context<Self>) {
        self.insert_text(text, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    fn insert_newline(&mut self, _: &InsertNewline, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(|buffer| buffer.insert("\n", EditKind::Standalone), cx);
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

    fn on_scroll_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(line_height) = self.last_layout.as_ref().map(|layout| layout.line_height) else {
            return;
        };
        let delta = event.delta.pixel_delta(line_height).y;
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
        let view_h = self.last_bounds.map_or(px(0.0), |b| b.size.height);
        let total_h = self
            .last_layout
            .as_ref()
            .map_or(px(0.0), |l| l.total_height);
        (total_h - view_h).max(px(0.0))
    }
}

impl TextEditor for TextArea {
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

    fn policy(&self) -> EditPolicy {
        EditPolicy {
            read_only: self.read_only,
            ..EditPolicy::default()
        }
    }

    fn drag_viewport(&self) -> Option<DragViewport> {
        Some(DragViewport {
            bounds: self.last_bounds?,
            axis: ScrollAxis::Vertical,
            scroll: self.scroll_offset,
            max_scroll: self.max_scroll(),
            line_height: self.last_layout.as_ref()?.line_height,
        })
    }

    fn set_drag_scroll(&mut self, scroll: Pixels) {
        self.scroll_offset = scroll;
        self.follow_caret = false;
    }

    fn offset_for_position(&self, position: Point<Pixels>) -> usize {
        if self.buffer.as_str().is_empty() {
            return 0;
        }
        let (Some(bounds), Some(layout)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        let x = position.x - bounds.left();
        let mut y = position.y - bounds.top() + self.scroll_offset;
        if y < px(0.0) {
            y = px(0.0);
        }
        let max_y = layout.total_height - px(1.0);
        if max_y > px(0.0) && y > max_y {
            y = max_y;
        }
        layout.offset_for_point(point(x, y))
    }

    fn bounds_for_offsets(
        &self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.last_layout.as_ref()?;
        let start = layout.point_for_offset(range.start)?;
        let top = element_bounds.top() + start.y - self.scroll_offset;
        let x = element_bounds.left() + start.x;
        Some(Bounds::from_corners(
            point(x, top),
            point(x, top + layout.line_height),
        ))
    }

    fn vertical_target(
        &mut self,
        below: bool,
        goal_x: Option<Pixels>,
        _: &mut Window,
    ) -> Option<(Pixels, usize)> {
        let layout = self.last_layout.as_ref()?;
        let caret = layout.point_for_offset(self.buffer.cursor())?;
        let goal_x = goal_x.unwrap_or(caret.x);
        let probe_y = vertical_probe_y(caret.y, layout.line_height, below, layout.total_height);
        Some((goal_x, layout.offset_for_point(point(goal_x, probe_y))))
    }
}

forward_input_handler!(TextArea);

fn apply_range(runs: &mut Vec<TextRun>, start: usize, end: usize, f: impl Fn(&mut TextRun)) {
    let mut out: Vec<TextRun> = Vec::with_capacity(runs.len() + 2);
    let mut pos = 0usize;
    for run in runs.drain(..) {
        let run_start = pos;
        let run_end = pos + run.len;
        pos = run_end;
        if run_end <= start || run_start >= end || run.len == 0 {
            out.push(run);
            continue;
        }
        let a = start.max(run_start);
        let b = end.min(run_end);
        if a > run_start {
            out.push(TextRun {
                len: a - run_start,
                ..run.clone()
            });
        }
        let mut mid = TextRun {
            len: b - a,
            ..run.clone()
        };
        f(&mut mid);
        out.push(mid);
        if run_end > b {
            out.push(TextRun {
                len: run_end - b,
                ..run
            });
        }
    }
    *runs = out;
}

fn tinted_runs(base: &TextRun, tints: &[TextTint], palette: &ForgePalette) -> Vec<TextRun> {
    let mut runs = Vec::with_capacity(tints.len() * 2 + 1);
    let mut pos = 0usize;
    for tint in tints {
        if tint.range.start < pos || tint.range.end > base.len {
            continue;
        }
        runs.push(TextRun {
            len: tint.range.start - pos,
            ..base.clone()
        });
        let mut font = base.font.clone();
        font.weight = tint.weight.unwrap_or(font.weight);
        runs.push(TextRun {
            len: tint.range.len(),
            font,
            color: (tint.color)(palette).into(),
            ..base.clone()
        });
        pos = tint.range.end;
    }
    runs.push(TextRun {
        len: base.len - pos,
        ..base.clone()
    });
    runs
}

struct RunStyle<'a> {
    base_color: Hsla,
    font: gpui::Font,
    tints: &'a [TextTint],
    palette: &'a ForgePalette,
}

fn build_runs(
    text: &SharedString,
    style: RunStyle<'_>,
    selection: &Range<usize>,
    selection_bg: Hsla,
    marked_range: Option<&Range<usize>>,
) -> Vec<TextRun> {
    let base = TextRun {
        len: text.len(),
        font: style.font,
        color: style.base_color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut runs = tinted_runs(&base, style.tints, style.palette);

    if let Some(marked) = marked_range {
        apply_range(&mut runs, marked.start, marked.end, |run| {
            run.underline = Some(UnderlineStyle {
                color: Some(run.color),
                thickness: COMPOSITION_UNDERLINE,
                wavy: false,
            });
        });
    } else if !selection.is_empty() && selection.end <= text.len() {
        apply_range(&mut runs, selection.start, selection.end, |run| {
            run.background_color = Some(selection_bg);
        });
    }

    runs.into_iter().filter(|run| run.len > 0).collect()
}

struct AreaElement {
    input: Entity<TextArea>,
}

struct PrepaintState {
    layout: Option<AreaLayout>,
    cursor: Option<PaintQuad>,
    scroll_offset: Pixels,
}

impl Element for AreaElement {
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
        style.size.height = relative(1.0).into();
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
        let marked_range = input.buffer.marked_range().cloned();
        let cursor = input.cursor_offset();
        let palette = cx.palette();
        let style = window.text_style();
        let line_height = window.line_height();

        let (display_text, base_color): (SharedString, Hsla) = if content.is_empty() {
            (input.placeholder.clone(), palette.text_faint.into())
        } else {
            (content.clone(), style.color)
        };

        let selection = if content.is_empty() {
            0..0
        } else {
            selected_range.clone()
        };
        let tints: &[TextTint] = if content.is_empty() {
            &[]
        } else {
            &input.tints
        };
        let mut font = style.font();
        if content.is_empty() {
            font.style = FontStyle::Italic;
        }
        let runs = build_runs(
            &display_text,
            RunStyle {
                base_color,
                font,
                tints,
                palette: &palette,
            },
            &selection,
            with_alpha(palette.brand, SELECTION_ALPHA).into(),
            marked_range.as_ref(),
        );

        let font_size = style.font_size.to_pixels(window.rem_size());
        let wrap_width = if bounds.size.width > px(0.0) {
            Some(bounds.size.width)
        } else {
            None
        };
        let shaped = window
            .text_system()
            .shape_text(display_text, font_size, &runs, wrap_width, None)
            .unwrap_or_default();

        let layout = AreaLayout::from_lines(shaped.into_iter().collect(), line_height);

        let view_h = bounds.size.height;
        let caret_point = if selected_range.is_empty() && !input.read_only {
            layout.point_for_offset(cursor)
        } else {
            None
        };
        let followed_caret = caret_point.filter(|_| input.follow_caret);
        let scroll_offset = layout.clamped_scroll(input.scroll_offset, followed_caret, view_h);

        let cursor = caret_point.map(|caret| {
            fill(
                Bounds::new(
                    point(
                        bounds.left() + caret.x,
                        bounds.top() + caret.y - scroll_offset,
                    ),
                    size(CARET_WIDTH, line_height),
                ),
                palette.text_primary,
            )
        });

        PrepaintState {
            layout: Some(layout),
            cursor,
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

        let scroll_offset = prepaint.scroll_offset;
        let Some(layout) = prepaint.layout.take() else {
            return;
        };

        for (i, line) in layout.lines.iter().enumerate() {
            let origin = point(
                bounds.left(),
                bounds.top() + layout.para_tops[i] - scroll_offset,
            );
            if let Err(error) = line.paint_background(
                origin,
                layout.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            ) {
                tracing::debug!(%error, "text area line background could not be painted");
            }
            if let Err(error) = line.paint(
                origin,
                layout.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            ) {
                tracing::debug!(%error, "text area line could not be painted");
            }
        }

        if focus_handle.is_focused(window)
            && self.input.read(cx).caret.is_lit()
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }

        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(layout);
            input.last_bounds = Some(bounds);
            input.scroll_offset = scroll_offset;
        });
    }
}

impl Focusable for TextArea {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let focus = self.focus_handle.clone();
        watch_focus(self, &focus, window, cx);
        let focused = focus.is_focused(window);
        let palette = cx.palette();
        let border_color = if focused {
            palette.border_active
        } else {
            palette.border_input
        };
        let border_color = if self.invalid {
            palette.danger
        } else {
            border_color
        };
        let surface = if self.on_surface {
            palette.elevated
        } else {
            palette.shell
        };
        let font_family = if self.mono {
            cx.mono_family()
        } else {
            cx.body_family()
        };

        let field = div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::insert_newline))
            .on_action(cx.listener(Self::paste))
            .on_scroll(cx.listener(Self::on_scroll_wheel));
        let field = with_multiline_actions(with_editing_actions(field, cx), cx)
            .w_full()
            .overflow_hidden()
            .font_family(font_family)
            .text_size(self.font_size)
            .text_color(palette.text_primary)
            .line_height(self.line_height)
            .h(self.height);
        let field = if self.plain {
            field.p(spacing(Spacing::Sm, density))
        } else {
            field
                .px(spacing(Spacing::Sm, density))
                .py(spacing(Spacing::Xs, density))
                .bg(surface)
                .border(BORDER_THIN)
                .border_color(border_color)
                .rounded(radius(Radius::Md))
        };
        field.child(AreaElement { input: cx.entity() })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::palette::FORGE_DEFAULT;
    use crate::test_support::{in_test_app, install_presentation};

    type AreaOp = fn(&mut TextArea, &mut Window, &mut Context<TextArea>);

    fn with_area<R>(
        cx: &mut gpui::TestAppContext,
        content: &str,
        f: impl FnOnce(&mut TextArea, &mut Window, &mut Context<TextArea>) -> R,
    ) -> R {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| TextArea::new("placeholder", cx));
        window
            .update(cx, |area, window, cx| {
                area.set_content(content.to_string(), cx);
                f(area, window, cx)
            })
            .unwrap()
    }

    fn with_painted_area<R>(
        cx: &mut gpui::TestAppContext,
        content: &str,
        f: impl FnOnce(&mut TextArea, &mut Window, &mut Context<TextArea>) -> R,
    ) -> R {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| TextArea::new("placeholder", cx));
        window
            .update(cx, |area, _window, cx| {
                area.set_content(content.to_string(), cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |area, window, cx| f(area, window, cx))
            .unwrap()
    }

    fn tall_content() -> String {
        (0..200)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[gpui::test]
    fn enter_inserts_newline_at_cursor_instead_of_submitting(cx: &mut gpui::TestAppContext) {
        let edited = with_area(cx, "abcd", |area, window, cx| {
            area.move_to(2, cx);
            area.insert_newline(&InsertNewline, window, cx);
            (area.content().to_string(), area.cursor_offset())
        });

        assert_eq!(edited, ("ab\ncd".to_string(), 3));
    }

    #[rstest]
    #[case::down(6, |area: &mut TextArea, window: &mut Window, cx: &mut Context<TextArea>| area.down(&Down, window, cx), [11, 18])]
    #[case::up(18, |area: &mut TextArea, window: &mut Window, cx: &mut Context<TextArea>| area.up(&Up, window, cx), [11, 6])]
    fn goal_column_holds_across_shorter_line(
        #[case] start: usize,
        #[case] step: AreaOp,
        #[case] expected: [usize; 2],
    ) {
        in_test_app(move |cx| {
            let stops = with_painted_area(cx, "long line\nx\nanother line", |area, window, cx| {
                area.move_to(start, cx);
                [(); 2].map(|()| {
                    step(area, window, cx);
                    area.cursor_offset()
                })
            });

            assert_eq!(stops, expected);
        });
    }

    #[gpui::test]
    fn paste_keeps_embedded_newlines(cx: &mut gpui::TestAppContext) {
        let pasted = with_area(cx, "", |area, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("a\nb\nc".to_string()));
            area.paste(&Paste, window, cx);
            (area.content().to_string(), area.cursor_offset())
        });

        assert_eq!(pasted, ("a\nb\nc".to_string(), 5));
    }

    #[rstest]
    #[case::home_to_start(|area: &mut TextArea, window: &mut Window, cx: &mut Context<TextArea>| area.home(&Home, window, cx), 6)]
    #[case::end_to_end(|area: &mut TextArea, window: &mut Window, cx: &mut Context<TextArea>| area.end(&End, window, cx), 12)]
    fn line_key_stays_on_current_hard_line(#[case] key: AreaOp, #[case] expected: usize) {
        in_test_app(move |cx| {
            let cursor = with_area(cx, "first\nsecond\nthird", |area, window, cx| {
                area.move_to(9, cx);
                key(area, window, cx);
                area.cursor_offset()
            });

            assert_eq!(cursor, expected);
        });
    }

    mod announcement {
        use super::*;

        fn changes_after(
            cx: &mut gpui::TestAppContext,
            f: impl FnOnce(&mut TextArea, &mut Window, &mut Context<TextArea>),
        ) -> (String, Vec<String>) {
            install_presentation(cx);
            let window = cx.add_window(|_window, cx| TextArea::new("placeholder", cx));
            let area = window.root(cx).unwrap();
            window
                .update(cx, |area, window, cx| {
                    area.replace_text_in_range(None, "ab", window, cx);
                })
                .unwrap();
            let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let sink = std::rc::Rc::clone(&heard);
            let _subscription = cx.update(|cx| {
                cx.subscribe(&area, move |_, event: &InputEvent, _| {
                    if let InputEvent::Changed(text) = event {
                        sink.borrow_mut().push(text.to_string());
                    }
                })
            });
            let content = window
                .update(cx, |area, window, cx| {
                    f(area, window, cx);
                    area.content().to_string()
                })
                .unwrap();
            let changes = heard.borrow().clone();
            (content, changes)
        }

        #[gpui::test]
        fn deleting_past_either_end_announces_nothing(cx: &mut gpui::TestAppContext) {
            let (content, changes) = changes_after(cx, |area, window, cx| {
                area.delete(&Delete, window, cx);
                area.move_to(0, cx);
                area.backspace(&Backspace, window, cx);
            });

            assert_eq!((content.as_str(), changes), ("ab", Vec::<String>::new()));
        }

        #[gpui::test]
        fn undo_redo_announce_restored_content(cx: &mut gpui::TestAppContext) {
            let (_, changes) = changes_after(cx, |area, window, cx| {
                area.undo(&Undo, window, cx);
                area.redo(&Redo, window, cx);
            });

            assert_eq!(changes, vec!["".to_string(), "ab".to_string()]);
        }

        #[gpui::test]
        fn undo_with_nothing_left_announces_nothing(cx: &mut gpui::TestAppContext) {
            let (_, changes) = changes_after(cx, |area, window, cx| {
                area.undo(&Undo, window, cx);
                area.undo(&Undo, window, cx);
                area.redo(&Redo, window, cx);
                area.redo(&Redo, window, cx);
            });

            assert_eq!(changes, vec!["".to_string(), "ab".to_string()]);
        }

        #[gpui::test]
        fn inserted_token_is_own_undo_step_apart_from_typing(cx: &mut gpui::TestAppContext) {
            let (_, changes) = changes_after(cx, |area, window, cx| {
                area.insert_at_caret("%x%", cx);
                area.undo(&Undo, window, cx);
                area.redo(&Redo, window, cx);
            });

            assert_eq!(changes, vec!["ab%x%", "ab", "ab%x%"]);
        }
    }

    mod set_content {
        use super::*;

        #[gpui::test]
        fn shows_top_with_caret_at_end(cx: &mut gpui::TestAppContext) {
            let content = tall_content();
            let (scroll, cursor) = with_painted_area(cx, &content, |area, _window, _cx| {
                (area.scroll_offset, area.cursor_offset())
            });

            assert_eq!((scroll, cursor), (px(0.0), content.len()));
        }

        #[gpui::test]
        fn returns_scrolled_area_to_top(cx: &mut gpui::TestAppContext) {
            let content = tall_content();
            install_presentation(cx);
            let window = cx.add_window(|_window, cx| TextArea::new("placeholder", cx));
            window
                .update(cx, |area, _window, cx| {
                    area.set_content(content.clone(), cx);
                    area.insert_at_caret("x", cx);
                })
                .unwrap();
            cx.run_until_parked();
            let scrolled = window.update(cx, |area, _, _| area.scroll_offset).unwrap();

            window
                .update(cx, |area, _, cx| area.set_content(content.clone(), cx))
                .unwrap();
            cx.run_until_parked();

            let after = window.update(cx, |area, _, _| area.scroll_offset).unwrap();
            assert_eq!((scrolled > px(0.0), after), (true, px(0.0)));
        }

        #[gpui::test]
        fn plain_content_drops_replaced_tints(cx: &mut gpui::TestAppContext) {
            let tints = with_area(cx, "abcd", |area, _window, cx| {
                area.set_tinted_content("abcd", vec![success(0..4)], cx);
                area.set_content("abcd", cx);
                area.tints.len()
            });

            assert_eq!(tints, 0);
        }

        #[gpui::test]
        fn tinted_content_keeps_reader_scroll_position(cx: &mut gpui::TestAppContext) {
            let content = tall_content();
            install_presentation(cx);
            let window = cx.add_window(|_window, cx| TextArea::new("placeholder", cx));
            window
                .update(cx, |area, _, cx| area.set_content(content.clone(), cx))
                .unwrap();
            cx.run_until_parked();
            let reading = px(30.0);

            window
                .update(cx, |area, _, cx| {
                    area.scroll_offset = reading;
                    area.set_tinted_content(content.clone(), vec![success(0..4)], cx);
                })
                .unwrap();
            cx.run_until_parked();

            let scroll = window.update(cx, |area, _, _| area.scroll_offset).unwrap();
            assert_eq!(scroll, reading);
        }
    }

    const RUN_TEXT_BYTES: usize = 10;

    fn base_run() -> TextRun {
        TextRun {
            len: RUN_TEXT_BYTES,
            font: gpui::font("Test"),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    }

    fn danger(range: Range<usize>, weight: Option<FontWeight>) -> TextTint {
        TextTint {
            range,
            color: |palette: &ForgePalette| palette.danger,
            weight,
        }
    }

    fn success(range: Range<usize>) -> TextTint {
        TextTint {
            range,
            color: |palette: &ForgePalette| palette.success,
            weight: None,
        }
    }

    mod tinted_runs {
        use super::*;

        fn tinted(tints: &[TextTint]) -> Vec<(Range<usize>, Hsla, FontWeight)> {
            let runs = tinted_runs(&base_run(), tints, &FORGE_DEFAULT);
            let mut pos = 0;
            runs.iter()
                .filter(|run| run.len > 0)
                .map(|run| {
                    let start = pos;
                    pos += run.len;
                    (start..pos, run.color, run.font.weight)
                })
                .collect()
        }

        #[test]
        fn untinted_text_is_one_base_run() {
            let base = base_run();

            assert_eq!(tinted(&[]), vec![(0..10, base.color, base.font.weight)]);
        }

        #[test]
        fn tint_paints_only_its_range_with_base_font_unless_weight_named() {
            let base = base_run();
            let red = Hsla::from(FORGE_DEFAULT.danger);
            let green = Hsla::from(FORGE_DEFAULT.success);

            assert_eq!(
                tinted(&[danger(2..4, Some(FontWeight::MEDIUM)), success(6..8)]),
                vec![
                    (0..2, base.color, base.font.weight),
                    (2..4, red, FontWeight::MEDIUM),
                    (4..6, base.color, base.font.weight),
                    (6..8, green, base.font.weight),
                    (8..10, base.color, base.font.weight),
                ],
            );
        }

        #[test]
        fn adjoining_tints_cover_text_without_base_gap() {
            let base = base_run();
            let red = Hsla::from(FORGE_DEFAULT.danger);
            let green = Hsla::from(FORGE_DEFAULT.success);

            assert_eq!(
                tinted(&[danger(0..4, None), success(4..10)]),
                vec![
                    (0..4, red, base.font.weight),
                    (4..10, green, base.font.weight),
                ],
            );
        }

        #[rstest]
        #[case::overlaps_previous(3..5)]
        #[case::past_text(8..11)]
        #[case::before_previous(0..1)]
        fn skips_invalid_tint_keeping_text_covered(#[case] skipped: Range<usize>) {
            let base = base_run();
            let red = Hsla::from(FORGE_DEFAULT.danger);

            assert_eq!(
                tinted(&[danger(2..4, None), success(skipped)]),
                vec![
                    (0..2, base.color, base.font.weight),
                    (2..4, red, base.font.weight),
                    (4..10, base.color, base.font.weight),
                ],
            );
        }
    }

    mod selection_over_tint {
        use super::*;

        fn selected_runs() -> (Vec<TextRun>, Hsla) {
            let text = SharedString::from("0123456789");
            let tints = [danger(2..6, None)];
            let base = base_run();
            let selection_bg = Hsla::from(FORGE_DEFAULT.brand);
            let runs = build_runs(
                &text,
                RunStyle {
                    base_color: base.color,
                    font: base.font.clone(),
                    tints: &tints,
                    palette: &FORGE_DEFAULT,
                },
                &(4..8),
                selection_bg,
                None,
            );
            (runs, selection_bg)
        }

        #[test]
        fn keeps_every_byte() {
            let (runs, _) = selected_runs();

            assert_eq!(runs.iter().map(|run| run.len).sum::<usize>(), 10);
        }

        #[test]
        fn splits_tint_keeping_its_color() {
            let (runs, selection_bg) = selected_runs();

            let selected: Vec<(usize, Hsla)> = runs
                .iter()
                .filter(|run| run.len > 0 && run.background_color == Some(selection_bg))
                .map(|run| (run.len, run.color))
                .collect();
            assert_eq!(
                selected,
                vec![(2, Hsla::from(FORGE_DEFAULT.danger)), (2, base_run().color)],
            );
        }
    }

    #[gpui::test]
    fn scroll_to_end_settles_on_last_row_after_paint(cx: &mut gpui::TestAppContext) {
        let content = tall_content();
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| TextArea::new("placeholder", cx));
        window
            .update(cx, |area, _, cx| area.set_content(content.clone(), cx))
            .unwrap();
        cx.run_until_parked();
        let (top_is_near_end, max_scroll) = window
            .update(cx, |area, _, _| {
                (area.is_near_end(px(24.0)), area.max_scroll())
            })
            .unwrap();

        window
            .update(cx, |area, _, cx| area.scroll_to_end(cx))
            .unwrap();
        cx.run_until_parked();

        let scroll = window.update(cx, |area, _, _| area.scroll_offset).unwrap();
        assert_eq!(
            (top_is_near_end, max_scroll > px(0.0), scroll),
            (false, true, max_scroll)
        );
    }

    #[rstest]
    #[case::at_slack(px(0.0), true)]
    #[case::one_px_under_slack(px(1.0), false)]
    fn near_end_includes_slack_boundary(#[case] shrink: Pixels, #[case] expected: bool) {
        in_test_app(move |cx| {
            let content = tall_content();
            let near = with_painted_area(cx, &content, |area, _window, _cx| {
                let distance = px(40.0);
                area.scroll_offset = area.max_scroll() - distance;
                area.is_near_end(distance - shrink)
            });

            assert_eq!(near, expected);
        });
    }

    #[rstest]
    #[case::idle(|area: &mut TextArea, cx: &mut Context<TextArea>| area.move_to(0, cx), false)]
    #[case::dragging(|area: &mut TextArea, _cx: &mut Context<TextArea>| area.motion.drag_selecting = true, true)]
    #[case::kept_selection(|area: &mut TextArea, _cx: &mut Context<TextArea>| area.buffer.select_to(2), true)]
    fn selection_in_progress_while_dragging_or_kept(
        #[case] prepare: fn(&mut TextArea, &mut Context<TextArea>),
        #[case] expected: bool,
    ) {
        in_test_app(move |cx| {
            let in_progress = with_area(cx, "abcd", |area, _window, cx| {
                area.move_to(0, cx);
                prepare(area, cx);
                area.selection_in_progress()
            });

            assert_eq!(in_progress, expected);
        });
    }
}
