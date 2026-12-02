use gpui::{App, Global, Pixels, Window, px};

use crate::tokens::BASE_REM_PX;

pub const ZOOM_LADDER: [u16; 7] = [75, 80, 90, 100, 110, 125, 150];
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

    pub fn rem_size(self) -> Pixels {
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

    use super::{InterfaceZoom, apply_interface_zoom};

    #[test]
    fn a_requested_percent_snaps_to_the_nearest_ladder_step_within_the_range() {
        for (requested, snapped) in [
            (0, 75),
            (74, 75),
            (75, 75),
            (76, 75),
            (79, 80),
            (100, 100),
            (104, 100),
            (106, 110),
            (137, 125),
            (138, 150),
            (150, 150),
            (151, 150),
            (200, 150),
            (u32::MAX, 150),
        ] {
            assert_eq!(
                InterfaceZoom::nearest(requested).percent(),
                snapped,
                "requested {requested}"
            );
        }
    }

    #[test]
    fn the_window_rem_scales_the_sixteen_px_base_by_the_zoom_percent() {
        for (percent, rem) in [
            (75, 12.0),
            (100, 16.0),
            (125, 20.0),
            (150, 24.0),
            (200, 24.0),
        ] {
            assert_eq!(
                InterfaceZoom::nearest(percent).rem_size(),
                px(rem),
                "{percent}%"
            );
        }
    }

    #[test]
    fn zooming_in_and_out_walks_the_ladder_one_step_at_a_time() {
        let walked_in: Vec<u16> =
            std::iter::successors(Some(InterfaceZoom::nearest(75)), |z| Some(z.zoomed_in()))
                .take(8)
                .map(InterfaceZoom::percent)
                .collect();
        let walked_out: Vec<u16> =
            std::iter::successors(Some(InterfaceZoom::nearest(150)), |z| Some(z.zoomed_out()))
                .take(8)
                .map(InterfaceZoom::percent)
                .collect();

        assert_eq!(walked_in, [75, 80, 90, 100, 110, 125, 150, 150]);
        assert_eq!(walked_out, [150, 125, 110, 100, 90, 80, 75, 75]);
    }

    #[gpui::test]
    fn applying_the_zoom_sets_the_window_rem_from_the_global_choice(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(InterfaceZoom::nearest(150)));
        let window = cx.add_empty_window();

        let rem = window.update(|window, cx| {
            apply_interface_zoom(window, cx);
            window.rem_size()
        });

        assert_eq!(rem, px(24.0));
    }

    #[gpui::test]
    fn applying_without_a_chosen_zoom_keeps_the_base_rem(cx: &mut TestAppContext) {
        let window = cx.add_empty_window();

        let rem = window.update(|window, cx| {
            window.set_rem_size(px(30.0));
            apply_interface_zoom(window, cx);
            window.rem_size()
        });

        assert_eq!(rem, px(16.0));
    }
}
