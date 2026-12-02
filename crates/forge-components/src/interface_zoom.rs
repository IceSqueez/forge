use gpui::{App, Global, Pixels, Window, px};

use crate::tokens::BASE_REM_PX;

pub const ZOOM_LADDER: [u16; 9] = [75, 80, 90, 100, 110, 125, 150, 175, 200];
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
