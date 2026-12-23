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
    None,
    Xxs,
    Xs,
    Sm,
    Md,
    Lg,
}

impl Spacing {
    fn base_px(self) -> f32 {
        match self {
            Self::None => 0.0,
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
    use gpui::{Pixels, Rems, TestAppContext, px};

    use super::{
        Density, FONT_BADGE, FONT_FIELD, FONT_HERO, FONT_LABEL, FONT_LG, FONT_MD, FONT_META,
        FONT_MICRO, FONT_ROLE_BADGE, FONT_ROW, FONT_SECTION_LABEL, FONT_SM, FONT_XL, FONT_XS,
        FONT_XXL, FONT_XXS, ModalSize, Radius, Spacing, at_window_rem, design_px, modal_width,
        radius, rems_from_design_px, scaled, spacing, to_design_px,
    };

    const ALL_DENSITIES: [Density; 3] = [Density::Compact, Density::Cozy, Density::Spacious];

    #[test]
    fn cozy_returns_every_value_unchanged_including_fractions() {
        for value in [0.0, 1.0, 2.0, 8.0, 10.5, 13.3, 100.0] {
            assert_eq!(design_px(scaled(px(value), Density::Cozy)), px(value));
        }
    }

    #[test]
    fn compact_and_spacious_round_to_whole_pixels_across_the_scale_and_off_scale() {
        for (base, compact, spacious) in [
            (4.0, 3.0, 5.0),
            (6.0, 5.0, 7.0),
            (10.0, 9.0, 12.0),
            (16.0, 14.0, 19.0),
            (24.0, 20.0, 29.0),
            (8.0, 7.0, 10.0),
            (12.0, 10.0, 14.0),
            (14.0, 12.0, 17.0),
            (18.0, 15.0, 22.0),
        ] {
            assert_eq!(
                design_px(scaled(px(base), Density::Compact)),
                px(compact),
                "compact {base}"
            );
            assert_eq!(
                design_px(scaled(px(base), Density::Spacious)),
                px(spacious),
                "spacious {base}"
            );
        }
    }

    #[test]
    fn hairline_values_stay_put_in_every_density() {
        for density in ALL_DENSITIES {
            for value in [1.0, 2.0] {
                assert_eq!(
                    design_px(scaled(px(value), density)),
                    px(value),
                    "{density:?} {value}"
                );
            }
        }
    }

    #[test]
    fn zero_stays_zero_in_every_density() {
        for density in ALL_DENSITIES {
            assert_eq!(design_px(scaled(px(0.0), density)), px(0.0));
        }
    }

    #[test]
    fn spacing_is_the_scaled_base_of_each_step() {
        for step in [
            (Spacing::None, 0.0),
            (Spacing::Xxs, 4.0),
            (Spacing::Xs, 6.0),
            (Spacing::Sm, 10.0),
            (Spacing::Md, 16.0),
            (Spacing::Lg, 24.0),
        ] {
            for density in ALL_DENSITIES {
                assert_eq!(spacing(step.0, density), scaled(px(step.1), density));
            }
        }
    }

    #[test]
    fn tighter_steps_spacious_to_cozy_to_compact_and_stops_at_compact() {
        assert_eq!(Density::Spacious.tighter(), Density::Cozy);
        assert_eq!(Density::Cozy.tighter(), Density::Compact);
        assert_eq!(Density::Compact.tighter(), Density::Compact);
    }

    const ZOOMED_REM: Pixels = px(20.0);

    #[gpui::test]
    fn every_token_resolves_to_its_design_px_at_the_default_window_rem(cx: &mut TestAppContext) {
        let tokens: [(Rems, f32); 23] = [
            (FONT_ROLE_BADGE, 8.5),
            (FONT_BADGE, 9.0),
            (FONT_SECTION_LABEL, 9.5),
            (FONT_MICRO, 10.0),
            (FONT_XXS, 10.5),
            (FONT_META, 11.0),
            (FONT_LABEL, 11.5),
            (FONT_XS, 12.0),
            (FONT_ROW, 12.5),
            (FONT_FIELD, 13.0),
            (FONT_SM, 14.0),
            (FONT_HERO, 15.0),
            (FONT_MD, 16.0),
            (FONT_LG, 18.0),
            (FONT_XL, 22.0),
            (FONT_XXL, 24.0),
            (radius(Radius::Sm), 6.0),
            (radius(Radius::Md), 9.0),
            (radius(Radius::Lg), 12.0),
            (radius(Radius::Pill), 999.0),
            (modal_width(ModalSize::Sm), 440.0),
            (modal_width(ModalSize::Md), 540.0),
            (modal_width(ModalSize::Lg), 640.0),
        ];
        let window = cx.add_empty_window();
        window.update(|window, _| {
            for (token, old_px) in tokens {
                assert_eq!(at_window_rem(token, window), px(old_px), "{old_px}");
            }
        });
    }

    #[gpui::test]
    fn tokens_follow_the_window_rem_when_zoomed(cx: &mut TestAppContext) {
        let window = cx.add_empty_window();
        window.update(|window, _| {
            window.set_rem_size(ZOOMED_REM);
            assert_eq!(at_window_rem(FONT_MD, window), ZOOMED_REM);
        });
    }

    #[test]
    fn density_rounds_in_design_px_before_the_zoom_applies() {
        let compact_sm = spacing(Spacing::Sm, Density::Compact);

        assert_eq!(compact_sm.to_pixels(ZOOMED_REM), px(11.25));
    }

    #[gpui::test]
    fn a_design_length_survives_the_trip_through_a_zoomed_window_rem(cx: &mut TestAppContext) {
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
    fn an_on_screen_length_reads_back_in_design_px_at_a_zoomed_window_rem(cx: &mut TestAppContext) {
        let window = cx.add_empty_window();
        let design = window.update(|window, _| {
            window.set_rem_size(ZOOMED_REM);
            to_design_px(px(25.0), window)
        });

        assert_eq!(design, px(20.0));
    }
}
