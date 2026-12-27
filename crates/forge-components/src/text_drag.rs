use std::time::Duration;

use gpui::{
    Bounds, CursorStyle, DispatchPhase, Entity, MouseMoveEvent, Pixels, Point, Window, point, px,
};

use crate::text_editing::TextEditor;

pub(crate) const DRAG_SCROLL_TICK: Duration = Duration::from_millis(16);

const STEP_CURVE: f32 = 1.2;
const STEP_DIVISOR: f32 = 16.0;
const MIN_STEP: Pixels = px(1.0);
const MAX_STEP: Pixels = px(120.0);
const MAX_MARGIN_SHARE: f32 = 3.0;
const LAST_ROW_INSET: Pixels = px(1.0);
const LINE_CENTER: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextEdge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DragViewport {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) axis: ScrollAxis,
    pub(crate) scroll: Pixels,
    pub(crate) max_scroll: Pixels,
    pub(crate) line_height: Pixels,
}

pub(crate) fn drag_scroll_speed(overshoot: Pixels) -> Pixels {
    let eased = f32::from(overshoot).max(0.0).powf(STEP_CURVE) / STEP_DIVISOR;
    px(eased).max(MIN_STEP).min(MAX_STEP)
}

impl DragViewport {
    fn extent(&self) -> (Pixels, Pixels) {
        match self.axis {
            ScrollAxis::Horizontal => (self.bounds.left(), self.bounds.right()),
            ScrollAxis::Vertical => (self.bounds.top(), self.bounds.bottom()),
        }
    }

    fn along(&self, pointer: Point<Pixels>) -> Pixels {
        match self.axis {
            ScrollAxis::Horizontal => pointer.x,
            ScrollAxis::Vertical => pointer.y,
        }
    }

    pub(crate) fn scroll_step(&self, pointer: Point<Pixels>) -> Pixels {
        let (start, end) = self.extent();
        let margin = self.line_height.min((end - start) / MAX_MARGIN_SHARE);
        let along = self.along(pointer);
        if along < start + margin {
            -drag_scroll_speed(start + margin - along).min(self.scroll)
        } else if along > end - margin {
            drag_scroll_speed(along - end + margin).min(self.max_scroll - self.scroll)
        } else {
            px(0.0)
        }
    }

    pub(crate) fn document_edge_past(&self, pointer: Point<Pixels>) -> Option<TextEdge> {
        let (start, end) = self.extent();
        let along = self.along(pointer);
        if along < start && self.scroll <= px(0.0) {
            Some(TextEdge::Start)
        } else if along > end && self.scroll >= self.max_scroll {
            Some(TextEdge::End)
        } else {
            None
        }
    }

    pub(crate) fn pinned(&self, pointer: Point<Pixels>) -> Point<Pixels> {
        let x = pointer.x.max(self.bounds.left()).min(self.bounds.right());
        match self.axis {
            ScrollAxis::Horizontal => {
                point(x, self.bounds.top() + self.bounds.size.height * LINE_CENTER)
            }
            ScrollAxis::Vertical => point(
                x,
                pointer
                    .y
                    .min(self.bounds.bottom() - LAST_ROW_INSET)
                    .max(self.bounds.top()),
            ),
        }
    }
}

pub(crate) fn paint_drag_tracking<T: TextEditor>(editor: &Entity<T>, window: &mut Window) {
    window.set_window_cursor_style(CursorStyle::IBeam);
    let editor = editor.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
        if phase == DispatchPhase::Capture {
            editor.update(cx, |editor, cx| {
                editor.drag_pointer_moved(event.position, event.pressed_button, cx);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use gpui::size;
    use rstest::rstest;

    use super::*;

    const TOP: f32 = 100.0;
    const BOTTOM: f32 = 300.0;
    const LEFT: f32 = 100.0;
    const RIGHT: f32 = 400.0;
    const MARGIN: f32 = 20.0;
    const MID_X: f32 = 250.0;
    const MID_Y: f32 = 200.0;
    const FAR_AWAY: f32 = -900.0;

    fn viewport(axis: ScrollAxis, scroll: f32, max_scroll: f32) -> DragViewport {
        DragViewport {
            bounds: Bounds::new(
                point(px(LEFT), px(TOP)),
                size(px(RIGHT - LEFT), px(BOTTOM - TOP)),
            ),
            axis,
            scroll: px(scroll),
            max_scroll: px(max_scroll),
            line_height: px(MARGIN),
        }
    }

    fn vertical(scroll: f32, max_scroll: f32) -> DragViewport {
        viewport(ScrollAxis::Vertical, scroll, max_scroll)
    }

    fn horizontal(scroll: f32, max_scroll: f32) -> DragViewport {
        viewport(ScrollAxis::Horizontal, scroll, max_scroll)
    }

    fn at_y(y: f32) -> Point<Pixels> {
        point(px(MID_X), px(y))
    }

    fn at_x(x: f32) -> Point<Pixels> {
        point(px(x), px(MID_Y))
    }

    mod drag_scroll_speed {
        use super::*;

        #[rstest]
        #[case::negative_overshoot(-50.0)]
        #[case::no_overshoot(0.0)]
        #[case::one_px_overshoot(1.0)]
        fn is_one_px_without_real_overshoot(#[case] overshoot: f32) {
            assert_eq!(drag_scroll_speed(px(overshoot)), px(1.0));
        }

        #[test]
        fn grows_with_overshoot() {
            assert!((f32::from(drag_scroll_speed(px(100.0))) - 15.7).abs() < 0.05);
        }

        #[test]
        fn never_decreases() {
            let speeds: Vec<f32> = (0..1000)
                .map(|overshoot| f32::from(drag_scroll_speed(px(overshoot as f32))))
                .collect();

            assert!(speeds.windows(2).all(|pair| pair[0] <= pair[1]));
        }

        #[rstest]
        #[case::at_cap(1000.0)]
        #[case::far_past_cap(100_000.0)]
        fn caps_at_maximum(#[case] overshoot: f32) {
            assert_eq!(drag_scroll_speed(px(overshoot)), px(120.0));
        }
    }

    mod scroll_step {
        use super::*;

        #[rstest]
        #[case::middle(MID_Y, 0.0)]
        #[case::top_margin_edge(TOP + MARGIN, 0.0)]
        #[case::bottom_margin_edge(BOTTOM - MARGIN, 0.0)]
        #[case::one_px_inside_top_margin(TOP + MARGIN - 1.0, -1.0)]
        #[case::one_px_inside_bottom_margin(BOTTOM - MARGIN + 1.0, 1.0)]
        #[case::far_above(FAR_AWAY, -120.0)]
        #[case::far_below(BOTTOM - FAR_AWAY, 120.0)]
        fn starts_one_px_inside_margin(#[case] y: f32, #[case] expected: f32) {
            assert_eq!(vertical(500.0, 1000.0).scroll_step(at_y(y)), px(expected));
        }

        #[rstest]
        #[case::half_px_above_start(TOP + MARGIN - 1.0, 0.5, -0.5)]
        #[case::at_start(TOP + MARGIN - 1.0, 0.0, 0.0)]
        #[case::half_px_below_end(BOTTOM - MARGIN + 1.0, 299.5, 0.5)]
        #[case::at_end(BOTTOM - MARGIN + 1.0, 300.0, 0.0)]
        fn clamps_to_document(#[case] y: f32, #[case] scroll: f32, #[case] expected: f32) {
            assert_eq!(vertical(scroll, 300.0).scroll_step(at_y(y)), px(expected));
        }

        #[rstest]
        #[case::vertical_ignores_x(vertical(50.0, 300.0), point(px(FAR_AWAY), px(MID_Y)), 0.0)]
        #[case::horizontal_ignores_y(horizontal(50.0, 300.0), point(px(MID_X), px(FAR_AWAY)), 0.0)]
        #[case::horizontal_left_margin(horizontal(50.0, 300.0), at_x(LEFT + MARGIN - 1.0), -1.0)]
        #[case::horizontal_right_margin(horizontal(50.0, 300.0), at_x(RIGHT - MARGIN + 1.0), 1.0)]
        fn follows_only_scroll_axis(
            #[case] field: DragViewport,
            #[case] pointer: Point<Pixels>,
            #[case] expected: f32,
        ) {
            assert_eq!(field.scroll_step(pointer), px(expected));
        }

        #[rstest]
        #[case::middle_third_edge(TOP + 10.0, 0.0)]
        #[case::one_px_above_middle_third(TOP + 9.0, -1.0)]
        fn short_field_keeps_still_middle_third(#[case] y: f32, #[case] expected: f32) {
            let mut short = vertical(50.0, 300.0);
            short.bounds.size.height = px(30.0);

            assert_eq!(short.scroll_step(at_y(y)), px(expected));
        }
    }

    mod document_edge_past {
        use super::*;

        #[rstest]
        #[case::above_at_start(TOP - 1.0, 0.0, 300.0, Some(TextEdge::Start))]
        #[case::above_with_scroll_left(TOP - 1.0, 0.5, 300.0, None)]
        #[case::on_top_edge(TOP, 0.0, 300.0, None)]
        #[case::below_at_end(BOTTOM + 1.0, 300.0, 300.0, Some(TextEdge::End))]
        #[case::below_with_scroll_left(BOTTOM + 1.0, 299.5, 300.0, None)]
        #[case::on_bottom_edge(BOTTOM, 300.0, 300.0, None)]
        #[case::inside_unscrollable(MID_Y, 0.0, 0.0, None)]
        #[case::above_unscrollable(TOP - 1.0, 0.0, 0.0, Some(TextEdge::Start))]
        #[case::below_unscrollable(BOTTOM + 1.0, 0.0, 0.0, Some(TextEdge::End))]
        fn is_past_only_outside_field_with_nothing_left_to_scroll(
            #[case] y: f32,
            #[case] scroll: f32,
            #[case] max_scroll: f32,
            #[case] expected: Option<TextEdge>,
        ) {
            assert_eq!(
                vertical(scroll, max_scroll).document_edge_past(at_y(y)),
                expected
            );
        }

        #[rstest]
        #[case::left_of_field(at_x(LEFT - 1.0), Some(TextEdge::Start))]
        #[case::right_of_field(at_x(RIGHT + 1.0), Some(TextEdge::End))]
        #[case::far_above_field(at_y(FAR_AWAY), None)]
        fn horizontal_field_reads_pointer_x(
            #[case] pointer: Point<Pixels>,
            #[case] expected: Option<TextEdge>,
        ) {
            assert_eq!(horizontal(0.0, 0.0).document_edge_past(pointer), expected);
        }
    }

    mod pinned {
        use super::*;

        #[rstest]
        #[case::inside(point(px(150.0), px(150.0)), point(px(150.0), px(150.0)))]
        #[case::left_of_field(point(px(LEFT - 5.0), px(150.0)), point(px(LEFT), px(150.0)))]
        #[case::right_of_field(point(px(RIGHT + 5.0), px(150.0)), point(px(RIGHT), px(150.0)))]
        #[case::above_field(point(px(150.0), px(TOP - 5.0)), point(px(150.0), px(TOP)))]
        #[case::below_field(point(px(150.0), px(BOTTOM + 5.0)), point(px(150.0), px(BOTTOM - 1.0)))]
        fn vertical_field_keeps_pointer_on_hittable_row(
            #[case] pointer: Point<Pixels>,
            #[case] expected: Point<Pixels>,
        ) {
            assert_eq!(vertical(0.0, 0.0).pinned(pointer), expected);
        }

        #[rstest]
        #[case::far_above(point(px(150.0), px(FAR_AWAY)), 150.0)]
        #[case::left_far_below(point(px(LEFT - 5.0), px(BOTTOM + 500.0)), LEFT)]
        #[case::right_on_top_edge(point(px(RIGHT + 5.0), px(TOP)), RIGHT)]
        fn horizontal_field_keeps_pointer_on_its_line(
            #[case] pointer: Point<Pixels>,
            #[case] expected_x: f32,
        ) {
            assert_eq!(
                horizontal(0.0, 0.0).pinned(pointer),
                point(px(expected_x), px(MID_Y))
            );
        }
    }
}
