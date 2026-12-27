use gpui::{
    App, IntoElement, ParentElement, Rems, RenderOnce, Rgba, Styled, Window, div, relative,
};

use crate::palette::ForgePalette;
use crate::tokens::design_rems;

const TRACK_HEIGHT: Rems = design_rems(3.0);
const TRACK_RADIUS: Rems = design_rems(2.0);

pub(crate) fn clamped_fraction(fraction: f32) -> f32 {
    if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[derive(IntoElement)]
pub struct ProgressBar {
    fraction: f32,
    fill: Rgba,
    track: Rgba,
}

pub fn progress_bar(fraction: f32, fill: Rgba, palette: &ForgePalette) -> ProgressBar {
    ProgressBar {
        fraction: clamped_fraction(fraction),
        fill,
        track: palette.surface_overlay,
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .w_full()
            .h(TRACK_HEIGHT)
            .rounded(TRACK_RADIUS)
            .bg(self.track)
            .child(
                div()
                    .h_full()
                    .w(relative(self.fraction))
                    .rounded(TRACK_RADIUS)
                    .bg(self.fill),
            )
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::clamped_fraction;

    mod clamped_fraction {
        use super::*;

        #[rstest]
        #[case::empty(0.0, 0.0)]
        #[case::partial(0.42, 0.42)]
        #[case::full(1.0, 1.0)]
        #[case::negative_zero(-0.0, 0.0)]
        #[case::below_zero(-0.5, 0.0)]
        #[case::above_one(1.5, 1.0)]
        #[case::nan(f32::NAN, 0.0)]
        #[case::infinity(f32::INFINITY, 0.0)]
        #[case::negative_infinity(f32::NEG_INFINITY, 0.0)]
        fn keeps_fill_inside_track(#[case] input: f32, #[case] expected: f32) {
            assert_eq!(clamped_fraction(input), expected);
        }
    }
}
