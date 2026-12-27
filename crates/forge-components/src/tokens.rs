use gpui::{BoxShadow, Pixels, Rems, Window, hsla, point, px};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Density {
    Compact,
    #[default]
    Cozy,
    Spacious,
}

impl Density {
    pub fn storage_key(self) -> &'static str {
        match self {
            Density::Compact => "compact",
            Density::Cozy => "cozy",
            Density::Spacious => "spacious",
        }
    }

    pub fn from_storage_key(key: &str) -> Option<Density> {
        match key {
            "compact" => Some(Density::Compact),
            "cozy" => Some(Density::Cozy),
            "spacious" => Some(Density::Spacious),
            _ => None,
        }
    }

    fn multiplier(self) -> f32 {
        match self {
            Density::Compact => 0.85,
            Density::Cozy => 1.0,
            Density::Spacious => 1.2,
        }
    }

    pub fn tighter(self) -> Density {
        match self {
            Density::Compact | Density::Cozy => Density::Compact,
            Density::Spacious => Density::Cozy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spacing {
    Xxs,
    Xs,
    Sm,
    Md,
    Lg,
}

impl Spacing {
    fn base_px(self) -> f32 {
        match self {
            Self::Xxs => 4.0,
            Self::Xs => 6.0,
            Self::Sm => 10.0,
            Self::Md => 16.0,
            Self::Lg => 24.0,
        }
    }
}

pub(crate) const BASE_REM_PX: f32 = 16.0;

pub const SIDE_PANEL_MAX_SHARE: f32 = 0.45;

pub const fn design_rems(design_px: f32) -> Rems {
    Rems(design_px / BASE_REM_PX)
}

pub const fn design_px(length: Rems) -> Pixels {
    px(length.0 * BASE_REM_PX)
}

pub fn at_window_rem(length: Rems, window: &Window) -> Pixels {
    length.to_pixels(window.rem_size())
}

pub fn rems_from_design_px(length: Pixels) -> Rems {
    design_rems(length.as_f32())
}

pub(crate) fn to_design_px(on_screen: Pixels, window: &Window) -> Pixels {
    px(on_screen / window.rem_size() * BASE_REM_PX)
}

pub fn viewport_design_width(window: &Window) -> Pixels {
    to_design_px(window.viewport_size().width, window)
}

pub fn spacing(s: Spacing, d: Density) -> Rems {
    scaled(px(s.base_px()), d)
}

pub fn scaled(value: Pixels, d: Density) -> Rems {
    match d {
        Density::Cozy => design_rems(value.as_f32()),
        Density::Compact | Density::Spacious => {
            design_rems((value.as_f32() * d.multiplier()).round())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Radius {
    Sm,
    Md,
    Lg,
    Pill,
}

pub const fn radius(r: Radius) -> Rems {
    match r {
        Radius::Sm => design_rems(6.0),
        Radius::Md => design_rems(9.0),
        Radius::Lg => design_rems(12.0),
        Radius::Pill => design_rems(999.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalSize {
    Sm,
    Md,
    Lg,
}

pub const fn modal_width(s: ModalSize) -> Rems {
    match s {
        ModalSize::Sm => design_rems(440.0),
        ModalSize::Md => design_rems(540.0),
        ModalSize::Lg => design_rems(640.0),
    }
}

pub const BORDER_THIN: Pixels = px(1.0);

pub const FONT_ROLE_BADGE: Rems = design_rems(8.5);
pub const FONT_BADGE: Rems = design_rems(9.0);
pub const FONT_SECTION_LABEL: Rems = design_rems(9.5);
pub const FONT_MICRO: Rems = design_rems(10.0);
pub const FONT_XXS: Rems = design_rems(10.5);
pub const FONT_META: Rems = design_rems(11.0);
pub const FONT_LABEL: Rems = design_rems(11.5);
pub const FONT_XS: Rems = design_rems(12.0);
pub const FONT_ROW: Rems = design_rems(12.5);
pub const FONT_FIELD: Rems = design_rems(13.0);
pub const FONT_SM: Rems = design_rems(14.0);
pub const FONT_HERO: Rems = design_rems(15.0);
pub const FONT_MD: Rems = design_rems(16.0);
pub const FONT_LG: Rems = design_rems(18.0);
pub const FONT_XL: Rems = design_rems(22.0);
pub const FONT_XXL: Rems = design_rems(24.0);

pub const ESCAPE_KEY: &str = "escape";
pub(crate) const ENTER_KEY: &str = "enter";
pub(crate) const SPACE_KEY: &str = "space";
pub const DRAG_SOURCE_OPACITY: f32 = 0.4;
pub const DISABLED_OPACITY: f32 = 0.5;
pub const ROW_OFF_OPACITY: f32 = 0.55;
pub const HOVER_FILL_ALPHA: f32 = 0.92;
pub const CTA_HOVER_ALPHA: f32 = 0.85;
pub const TINT_FILL_ALPHA: f32 = 0.10;
pub const TINT_STRONG_FILL_ALPHA: f32 = 0.12;
pub const TINT_BORDER_ALPHA: f32 = 0.30;
pub const ROW_HOVER_WASH_ALPHA: f32 = 0.06;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Elevation {
    Popover,
    Toast,
}

const ELEVATION_SHADOW_ALPHA: f32 = 0.4;

pub(crate) fn elevation_shadow(e: Elevation) -> Vec<BoxShadow> {
    let (offset_y, blur) = match e {
        Elevation::Popover => (px(10.0), px(30.0)),
        Elevation::Toast => (px(8.0), px(24.0)),
    };
    vec![BoxShadow {
        color: hsla(0.0, 0.0, 0.0, ELEVATION_SHADOW_ALPHA),
        offset: point(px(0.0), offset_y),
        blur_radius: blur,
        spread_radius: px(0.0),
        inset: false,
    }]
}

pub(crate) const DEFAULT_BODY_FAMILY: &str = "Inter";
pub(crate) const DEFAULT_MONO_FAMILY: &str = "JetBrains Mono";

#[cfg(test)]
mod tests {
    use gpui::{Pixels, TestAppContext, px};
    use rstest::rstest;

    use super::{
        Density, FONT_MD, Spacing, at_window_rem, design_px, rems_from_design_px, scaled, spacing,
        to_design_px,
    };

    mod scaled {
        use super::*;

        #[rstest]
        #[case::zero(0.0)]
        #[case::one(1.0)]
        #[case::two(2.0)]
        #[case::eight(8.0)]
        #[case::half_fraction(10.5)]
        #[case::third_fraction(13.3)]
        #[case::hundred(100.0)]
        fn keeps_value_unchanged_in_cozy(#[case] value: f32) {
            assert_eq!(design_px(scaled(px(value), Density::Cozy)), px(value));
        }

        #[rstest]
        #[case::four_px(4.0, 3.0, 5.0)]
        #[case::six_px(6.0, 5.0, 7.0)]
        #[case::ten_px(10.0, 9.0, 12.0)]
        #[case::sixteen_px(16.0, 14.0, 19.0)]
        #[case::twenty_four_px(24.0, 20.0, 29.0)]
        #[case::off_scale_eight_px(8.0, 7.0, 10.0)]
        #[case::off_scale_twelve_px(12.0, 10.0, 14.0)]
        #[case::off_scale_fourteen_px(14.0, 12.0, 17.0)]
        #[case::off_scale_eighteen_px(18.0, 15.0, 22.0)]
        fn rounds_compact_or_spacious_to_whole_pixels(
            #[case] base: f32,
            #[case] compact: f32,
            #[case] spacious: f32,
        ) {
            assert_eq!(
                (
                    design_px(scaled(px(base), Density::Compact)),
                    design_px(scaled(px(base), Density::Spacious))
                ),
                (px(compact), px(spacious))
            );
        }

        #[rstest]
        #[case::zero(0.0)]
        #[case::one_px(1.0)]
        #[case::two_px(2.0)]
        fn keeps_hairline_in_every_density(
            #[case] value: f32,
            #[values(Density::Compact, Density::Cozy, Density::Spacious)] density: Density,
        ) {
            assert_eq!(design_px(scaled(px(value), density)), px(value));
        }
    }

    #[rstest]
    #[case::spacious_to_cozy(Density::Spacious, Density::Cozy)]
    #[case::cozy_to_compact(Density::Cozy, Density::Compact)]
    #[case::compact_stays_compact(Density::Compact, Density::Compact)]
    fn tighter_steps_one_density_down(#[case] density: Density, #[case] expected: Density) {
        assert_eq!(density.tighter(), expected);
    }

    const ZOOMED_REM: Pixels = px(20.0);

    #[gpui::test]
    fn at_window_rem_follows_zoomed_window_rem(cx: &mut TestAppContext) {
        let window = cx.add_empty_window();
        window.update(|window, _| {
            window.set_rem_size(ZOOMED_REM);
            assert_eq!(at_window_rem(FONT_MD, window), ZOOMED_REM);
        });
    }

    #[test]
    fn spacing_rounds_density_in_design_px_before_zoom() {
        let compact_sm = spacing(Spacing::Sm, Density::Compact);

        assert_eq!(compact_sm.to_pixels(ZOOMED_REM), px(11.25));
    }

    #[gpui::test]
    fn design_length_survives_round_trip_through_zoomed_rem(cx: &mut TestAppContext) {
        let design = px(37.0);
        let window = cx.add_empty_window();
        let back = window.update(|window, _| {
            window.set_rem_size(ZOOMED_REM);
            let on_screen = at_window_rem(rems_from_design_px(design), window);
            to_design_px(on_screen, window)
        });

        assert_eq!(back, design);
    }

    #[gpui::test]
    fn on_screen_length_reads_back_in_design_px_at_zoomed_rem(cx: &mut TestAppContext) {
        let window = cx.add_empty_window();
        let design = window.update(|window, _| {
            window.set_rem_size(ZOOMED_REM);
            to_design_px(px(25.0), window)
        });

        assert_eq!(design, px(20.0));
    }
}
