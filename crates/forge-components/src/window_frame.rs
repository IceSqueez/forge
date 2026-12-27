use gpui::{
    AnyElement, App, Bounds, BoxShadow, Corners, CursorStyle, Decorations, Global, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, Rems, ResizeEdge,
    Size, Styled, Tiling, Window, canvas, div, prelude::FluentBuilder, px,
};

use crate::palette::ForgePalette;
use crate::tokens::{BORDER_THIN, Radius, at_window_rem, radius};

const CLIENT_SHADOW: Pixels = px(10.0);
const CLIENT_CORNER: Rems = radius(Radius::Md);
const SQUARE_CORNER: Pixels = px(0.0);
const NO_INSET: Pixels = px(0.0);
const CORNER_GRAB_SCALE: f32 = 1.5;
const SHADOW_BLUR_SHARE: f32 = 0.5;

struct HoveredResizeEdge(Option<ResizeEdge>);

impl Global for HoveredResizeEdge {}

fn client_frame_tiling(window: &Window) -> Option<Tiling> {
    match window.window_decorations() {
        Decorations::Server => None,
        Decorations::Client { .. } if window.is_fullscreen() || window.is_maximized() => {
            Some(Tiling::tiled())
        }
        Decorations::Client { tiling } => Some(tiling),
    }
}

pub fn client_corners(window: &Window) -> Corners<Pixels> {
    client_frame_tiling(window)
        .map(|tiling| rounded_corners(tiling, at_window_rem(CLIENT_CORNER, window)))
        .unwrap_or_default()
}

fn rounded_corners(tiling: Tiling, rounded: Pixels) -> Corners<Pixels> {
    let corner = |vertical: bool, horizontal: bool| {
        if vertical || horizontal {
            SQUARE_CORNER
        } else {
            rounded
        }
    };
    Corners {
        top_left: corner(tiling.top, tiling.left),
        top_right: corner(tiling.top, tiling.right),
        bottom_left: corner(tiling.bottom, tiling.left),
        bottom_right: corner(tiling.bottom, tiling.right),
    }
}

fn resize_edge(
    position: Point<Pixels>,
    window_size: Size<Pixels>,
    tiling: Tiling,
) -> Option<ResizeEdge> {
    let grab = CLIENT_SHADOW * CORNER_GRAB_SCALE;
    let interior = Bounds::new(Point::default(), window_size).inset(grab);
    if interior.contains(&position) {
        return None;
    }

    let near_left = position.x < grab;
    let near_right = position.x > window_size.width - grab;
    let near_top = position.y < grab;
    let near_bottom = position.y > window_size.height - grab;

    if !tiling.top && !tiling.left && near_top && near_left {
        return Some(ResizeEdge::TopLeft);
    }
    if !tiling.top && !tiling.right && near_top && near_right {
        return Some(ResizeEdge::TopRight);
    }
    if !tiling.bottom && !tiling.left && near_bottom && near_left {
        return Some(ResizeEdge::BottomLeft);
    }
    if !tiling.bottom && !tiling.right && near_bottom && near_right {
        return Some(ResizeEdge::BottomRight);
    }

    if !tiling.top && position.y < CLIENT_SHADOW {
        Some(ResizeEdge::Top)
    } else if !tiling.bottom && position.y > window_size.height - CLIENT_SHADOW {
        Some(ResizeEdge::Bottom)
    } else if !tiling.left && position.x < CLIENT_SHADOW {
        Some(ResizeEdge::Left)
    } else if !tiling.right && position.x > window_size.width - CLIENT_SHADOW {
        Some(ResizeEdge::Right)
    } else {
        None
    }
}

fn edge_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

fn track_hovered_edge(edge: Option<ResizeEdge>, window: &mut Window, cx: &mut App) {
    let previous = cx
        .try_global::<HoveredResizeEdge>()
        .and_then(|hovered| hovered.0);
    if previous != edge {
        cx.set_global(HoveredResizeEdge(edge));
        window.refresh();
    }
}

pub fn window_frame(
    content: impl IntoElement,
    palette: &ForgePalette,
    window: &mut Window,
) -> AnyElement {
    let Some(tiling) = client_frame_tiling(window) else {
        window.set_client_inset(NO_INSET);
        return div().size_full().child(content).into_any_element();
    };
    window.set_client_inset(CLIENT_SHADOW);

    let corners = rounded_corners(tiling, at_window_rem(CLIENT_CORNER, window));
    let resizable = window.is_resizable();
    let floating = !tiling.is_tiled();

    let surface = div()
        .size_full()
        .cursor(CursorStyle::Arrow)
        .rounded_tl(corners.top_left)
        .rounded_tr(corners.top_right)
        .rounded_bl(corners.bottom_left)
        .rounded_br(corners.bottom_right)
        .bg(palette.base)
        .border_color(palette.border_regular)
        .when(!tiling.top, |surface| surface.border_t(BORDER_THIN))
        .when(!tiling.bottom, |surface| surface.border_b(BORDER_THIN))
        .when(!tiling.left, |surface| surface.border_l(BORDER_THIN))
        .when(!tiling.right, |surface| surface.border_r(BORDER_THIN))
        .when(floating, |surface| {
            surface.shadow(vec![
                BoxShadow::new(SQUARE_CORNER, SQUARE_CORNER, palette.scrim.into())
                    .blur_radius(CLIENT_SHADOW * SHADOW_BLUR_SHARE),
            ])
        })
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .child(content);

    div()
        .id("window-frame")
        .size_full()
        .when(!tiling.top, |frame| frame.pt(CLIENT_SHADOW))
        .when(!tiling.bottom, |frame| frame.pb(CLIENT_SHADOW))
        .when(!tiling.left, |frame| frame.pl(CLIENT_SHADOW))
        .when(!tiling.right, |frame| frame.pr(CLIENT_SHADOW))
        .when(resizable, |frame| {
            frame
                .on_mouse_move(move |event, window, cx| {
                    let edge = resize_edge(event.position, window.viewport_size(), tiling);
                    track_hovered_edge(edge, window, cx);
                })
                .on_mouse_down(MouseButton::Left, move |event, window, _| {
                    if let Some(edge) = resize_edge(event.position, window.viewport_size(), tiling)
                    {
                        window.start_window_resize(edge);
                    }
                })
        })
        .child(surface)
        .when(resizable, |frame| {
            frame.child(
                canvas(
                    |_, window, _| {
                        window.insert_hitbox(
                            Bounds::new(Point::default(), window.viewport_size()),
                            HitboxBehavior::Normal,
                        )
                    },
                    move |_, hitbox, window, _| {
                        if let Some(edge) =
                            resize_edge(window.mouse_position(), window.viewport_size(), tiling)
                        {
                            window.set_cursor_style(edge_cursor(edge), &hitbox);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::{Corners, Pixels, Point, ResizeEdge, Size, Tiling, point, px, size};
    use rstest::rstest;

    use super::{CLIENT_CORNER, SQUARE_CORNER, resize_edge, rounded_corners};
    use crate::tokens::design_px;

    fn window() -> Size<Pixels> {
        size(px(800.0), px(600.0))
    }

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    fn left_tiled() -> Tiling {
        Tiling {
            left: true,
            ..Tiling::default()
        }
    }

    mod resize_edge {
        use super::*;

        #[rstest]
        #[case::top(at(400.0, 5.0), ResizeEdge::Top)]
        #[case::bottom(at(400.0, 595.0), ResizeEdge::Bottom)]
        #[case::left(at(5.0, 300.0), ResizeEdge::Left)]
        #[case::right(at(795.0, 300.0), ResizeEdge::Right)]
        #[case::top_left(at(5.0, 5.0), ResizeEdge::TopLeft)]
        #[case::top_right(at(795.0, 5.0), ResizeEdge::TopRight)]
        #[case::bottom_left(at(5.0, 595.0), ResizeEdge::BottomLeft)]
        #[case::bottom_right(at(795.0, 595.0), ResizeEdge::BottomRight)]
        fn floating_window_resizes_from_edge_with_corners_winning(
            #[case] position: Point<Pixels>,
            #[case] expected: ResizeEdge,
        ) {
            assert_eq!(
                resize_edge(position, window(), Tiling::default()),
                Some(expected)
            );
        }

        #[rstest]
        #[case::inside_shadow_strip(at(9.0, 300.0), Some(ResizeEdge::Left))]
        #[case::at_strip_end(at(10.0, 300.0), None)]
        #[case::past_strip(at(14.0, 300.0), None)]
        #[case::top_left_corner_grab(at(14.0, 14.0), Some(ResizeEdge::TopLeft))]
        #[case::bottom_right_corner_grab(at(786.0, 586.0), Some(ResizeEdge::BottomRight))]
        #[case::past_corner_grab(at(15.0, 15.0), None)]
        #[case::center(at(400.0, 300.0), None)]
        fn past_shadow_strip_only_corner_grab_resizes(
            #[case] position: Point<Pixels>,
            #[case] expected: Option<ResizeEdge>,
        ) {
            assert_eq!(resize_edge(position, window(), Tiling::default()), expected);
        }

        #[rstest]
        #[case::top(at(400.0, 5.0))]
        #[case::bottom(at(400.0, 595.0))]
        #[case::left(at(5.0, 300.0))]
        #[case::right(at(795.0, 300.0))]
        #[case::top_left(at(5.0, 5.0))]
        #[case::top_right(at(795.0, 5.0))]
        #[case::bottom_left(at(5.0, 595.0))]
        #[case::bottom_right(at(795.0, 595.0))]
        fn fully_tiled_window_offers_none_on_border(#[case] position: Point<Pixels>) {
            assert_eq!(resize_edge(position, window(), Tiling::tiled()), None);
        }

        #[rstest]
        #[case::tiled_left_side(at(5.0, 300.0), None)]
        #[case::free_right_side(at(795.0, 300.0), Some(ResizeEdge::Right))]
        #[case::free_top_side(at(400.0, 5.0), Some(ResizeEdge::Top))]
        #[case::top_left_corner(at(5.0, 5.0), Some(ResizeEdge::Top))]
        #[case::bottom_left_corner(at(5.0, 595.0), Some(ResizeEdge::Bottom))]
        #[case::top_right_corner(at(795.0, 5.0), Some(ResizeEdge::TopRight))]
        fn left_tiled_window_resizes_only_along_free_sides(
            #[case] position: Point<Pixels>,
            #[case] expected: Option<ResizeEdge>,
        ) {
            assert_eq!(resize_edge(position, window(), left_tiled()), expected);
        }
    }

    mod rounded_corners {
        use super::*;

        #[derive(Clone, Copy)]
        enum Corner {
            Round,
            Square,
        }

        use Corner::{Round, Square};

        #[rstest]
        #[case::floating(Tiling::default(), [Round, Round, Round, Round])]
        #[case::left_tiled(left_tiled(), [Square, Round, Square, Round])]
        #[case::top_tiled(Tiling { top: true, ..Tiling::default() }, [Square, Square, Round, Round])]
        #[case::bottom_right_tiled(
            Tiling { bottom: true, right: true, ..Tiling::default() },
            [Round, Square, Square, Square]
        )]
        fn square_corners_touching_tiled_side(
            #[case] tiling: Tiling,
            #[case] expected: [Corner; 4],
        ) {
            let rounded = design_px(CLIENT_CORNER);
            let radius = |corner: Corner| match corner {
                Round => rounded,
                Square => SQUARE_CORNER,
            };
            let [top_left, top_right, bottom_left, bottom_right] = expected.map(radius);

            assert_eq!(
                rounded_corners(tiling, rounded),
                Corners {
                    top_left,
                    top_right,
                    bottom_left,
                    bottom_right,
                }
            );
        }
    }
}
