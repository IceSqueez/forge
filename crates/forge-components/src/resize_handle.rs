use crate::BORDER_THIN;
use crate::tokens::{design_rems, to_design_px};
use gpui::{
    App, AppContext, Context, CursorStyle, Div, DragMoveEvent, InteractiveElement, IntoElement,
    ParentElement, Pixels, Rems, Render, StatefulInteractiveElement, Styled, Window, div,
};

use crate::palette::ForgePalette;

const RESIZE_VISUAL_W: Pixels = BORDER_THIN;
const RESIZE_HIT_W: Rems = design_rems(8.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResizeEdge {
    Left,
    Right,
    Top,
}

impl ResizeEdge {
    fn is_horizontal(self) -> bool {
        matches!(self, ResizeEdge::Left | ResizeEdge::Right)
    }
}

pub(crate) fn clamp_extent(raw: Pixels, min: Pixels, max: Pixels) -> Pixels {
    raw.min(max).max(min)
}

#[derive(Clone, Copy, Debug)]
pub struct ResizeRange {
    pub min: Pixels,
    pub max: Pixels,
}

struct ResizeGhost;

impl Render for ResizeGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub fn install_resize<T: 'static>(
    panel: Div,
    marker: T,
    id: &'static str,
    edge: ResizeEdge,
    range: ResizeRange,
    palette: &ForgePalette,
    handler: impl Fn(&Pixels, &mut Window, &mut App) + 'static,
) -> Div {
    let horizontal = edge.is_horizontal();
    let mut line = div().bg(palette.border_input).group_hover(id, {
        let hover = palette.border_active;
        move |s| s.bg(hover)
    });
    line = if horizontal {
        line.w(RESIZE_VISUAL_W).h_full()
    } else {
        line.h(RESIZE_VISUAL_W).w_full()
    };

    let mut strip = div().absolute().flex();
    strip = match edge {
        ResizeEdge::Left => strip
            .top_0()
            .left_0()
            .h_full()
            .w(RESIZE_HIT_W)
            .justify_start(),
        ResizeEdge::Right => strip
            .top_0()
            .right_0()
            .h_full()
            .w(RESIZE_HIT_W)
            .justify_end(),
        ResizeEdge::Top => strip
            .left_0()
            .top_0()
            .w_full()
            .h(RESIZE_HIT_W)
            .flex_col()
            .justify_start(),
    };
    let cursor = if horizontal {
        CursorStyle::ResizeLeftRight
    } else {
        CursorStyle::ResizeUpDown
    };
    let strip = strip
        .group(id)
        .cursor(cursor)
        .id(id)
        .on_drag(marker, |_, _, _, cx| cx.new(|_| ResizeGhost))
        .child(line);

    panel
        .relative()
        .on_drag_move(move |e: &DragMoveEvent<T>, window, cx| {
            let raw = match edge {
                ResizeEdge::Left => e.bounds.right() - e.event.position.x,
                ResizeEdge::Right => e.event.position.x - e.bounds.left(),
                ResizeEdge::Top => e.bounds.bottom() - e.event.position.y,
            };
            let extent = clamp_extent(to_design_px(raw, window), range.min, range.max);
            handler(&extent, window, cx);
        })
        .child(strip)
}

#[cfg(test)]
mod tests {
    use gpui::px;
    use rstest::rstest;

    use super::*;

    const MIN: Pixels = px(200.0);
    const MAX: Pixels = px(400.0);

    mod clamp_extent {
        use super::*;

        #[rstest]
        #[case::below_min(px(199.0), MIN)]
        #[case::at_min(MIN, MIN)]
        #[case::above_min(px(201.0), px(201.0))]
        #[case::below_max(px(399.0), px(399.0))]
        #[case::at_max(MAX, MAX)]
        #[case::above_max(px(401.0), MAX)]
        fn holds_drag_inside_range(#[case] raw: Pixels, #[case] expected: Pixels) {
            assert_eq!(clamp_extent(raw, MIN, MAX), expected);
        }

        #[rstest]
        #[case::below(px(100.0))]
        #[case::between(px(300.0))]
        #[case::above(px(500.0))]
        fn settles_on_minimum_when_range_inverted(#[case] raw: Pixels) {
            assert_eq!(clamp_extent(raw, MAX, MIN), MAX);
        }
    }
}
