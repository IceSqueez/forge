use gpui::{App, Global, Pixels, Window, px};

use crate::tokens::BASE_REM_PX;

const ZOOM_LADDER: [u16; 7] = [75, 80, 90, 100, 110, 125, 150];
pub const DEFAULT_ZOOM_PERCENT: u16 = 100;
pub const MIN_ZOOM_PERCENT: u16 = ZOOM_LADDER[0];
pub const MAX_ZOOM_PERCENT: u16 = ZOOM_LADDER[ZOOM_LADDER.len() - 1];

const PERCENT_SCALE: f32 = 100.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterfaceZoom {
    percent: u16,
}

impl InterfaceZoom {
    pub fn nearest(percent: u32) -> Self {
        let percent = ZOOM_LADDER
            .into_iter()
            .min_by_key(|step| u32::from(*step).abs_diff(percent))
            .unwrap_or(DEFAULT_ZOOM_PERCENT);
        Self { percent }
    }

    pub fn ladder() -> impl DoubleEndedIterator<Item = Self> {
        ZOOM_LADDER.into_iter().map(|percent| Self { percent })
    }

    pub fn zoomed_in(self) -> Self {
        Self::ladder()
            .find(|step| step.percent > self.percent)
            .unwrap_or(self)
    }

    pub fn zoomed_out(self) -> Self {
        Self::ladder()
            .rev()
            .find(|step| step.percent < self.percent)
            .unwrap_or(self)
    }

    pub fn percent(self) -> u16 {
        self.percent
    }

    fn rem_size(self) -> Pixels {
        px(BASE_REM_PX * f32::from(self.percent) / PERCENT_SCALE)
    }
}

impl Default for InterfaceZoom {
    fn default() -> Self {
        Self {
            percent: DEFAULT_ZOOM_PERCENT,
        }
    }
}

impl Global for InterfaceZoom {}

pub fn apply_interface_zoom(window: &mut Window, cx: &App) {
    let zoom = cx
        .try_global::<InterfaceZoom>()
        .copied()
        .unwrap_or_default();
    window.set_rem_size(zoom.rem_size());
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, px};
    use rstest::rstest;

    use super::{InterfaceZoom, apply_interface_zoom};

    mod nearest {
        use super::*;

        #[rstest]
        #[case::zero(0, 75)]
        #[case::below_bottom(74, 75)]
        #[case::at_bottom(75, 75)]
        #[case::rounds_down_to_bottom(76, 75)]
        #[case::rounds_up_to_next_step(79, 80)]
        #[case::exact_step(100, 100)]
        #[case::rounds_down_to_step(104, 100)]
        #[case::rounds_up_to_step(106, 110)]
        #[case::rounds_down_below_midpoint(137, 125)]
        #[case::rounds_up_at_midpoint(138, 150)]
        #[case::at_top(150, 150)]
        #[case::above_top(151, 150)]
        #[case::far_above_top(200, 150)]
        #[case::max_u32(u32::MAX, 150)]
        fn snaps_to_closest_step_within_range(#[case] requested: u32, #[case] snapped: u16) {
            assert_eq!(InterfaceZoom::nearest(requested).percent(), snapped);
        }
    }

    mod rem_size {
        use super::*;

        #[rstest]
        #[case::bottom(75, 12.0)]
        #[case::base(100, 16.0)]
        #[case::step(125, 20.0)]
        #[case::top(150, 24.0)]
        #[case::above_top(200, 24.0)]
        fn scales_sixteen_px_base_by_percent(#[case] percent: u32, #[case] rem: f32) {
            assert_eq!(InterfaceZoom::nearest(percent).rem_size(), px(rem));
        }
    }

    mod ladder_walk {
        use super::*;

        #[rstest]
        #[case::zoom_in(75, InterfaceZoom::zoomed_in, [75, 80, 90, 100, 110, 125, 150, 150])]
        #[case::zoom_out(150, InterfaceZoom::zoomed_out, [150, 125, 110, 100, 90, 80, 75, 75])]
        fn moves_one_step_at_time_stopping_at_end(
            #[case] start: u32,
            #[case] step: fn(InterfaceZoom) -> InterfaceZoom,
            #[case] expected: [u16; 8],
        ) {
            let walked: Vec<u16> =
                std::iter::successors(Some(InterfaceZoom::nearest(start)), |z| Some(step(*z)))
                    .take(8)
                    .map(InterfaceZoom::percent)
                    .collect();

            assert_eq!(walked, expected);
        }
    }

    mod apply_interface_zoom {
        use super::*;

        #[gpui::test]
        fn sets_window_rem_from_global_choice(cx: &mut TestAppContext) {
            cx.update(|cx| cx.set_global(InterfaceZoom::nearest(150)));
            let window = cx.add_empty_window();

            let rem = window.update(|window, cx| {
                apply_interface_zoom(window, cx);
                window.rem_size()
            });

            assert_eq!(rem, px(24.0));
        }

        #[gpui::test]
        fn keeps_base_rem_without_chosen_zoom(cx: &mut TestAppContext) {
            let window = cx.add_empty_window();

            let rem = window.update(|window, cx| {
                window.set_rem_size(px(30.0));
                apply_interface_zoom(window, cx);
                window.rem_size()
            });

            assert_eq!(rem, px(16.0));
        }
    }
}
