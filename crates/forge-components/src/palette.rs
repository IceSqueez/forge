use gpui::Rgba;

pub type PaletteColor = fn(&ForgePalette) -> Rgba;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForgePalette {
    pub base: Rgba,
    pub shell: Rgba,
    pub elevated: Rgba,

    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub text_faint: Rgba,
    pub text_extreme_faint: Rgba,

    pub border_regular: Rgba,
    pub border_input: Rgba,
    pub border_active: Rgba,

    pub surface_overlay: Rgba,

    pub brand: Rgba,
    pub theme_brand: Rgba,
    pub accent_mauve: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub info: Rgba,
    pub danger: Rgba,
    pub accent_peach: Rgba,
    pub accent_pink_light: Rgba,
    pub accent_teal: Rgba,
    pub disabled: Rgba,

    pub platform_twitch: Rgba,
    pub platform_youtube: Rgba,
    pub platform_kick: Rgba,

    pub code_keyword: Rgba,
    pub code_fn: Rgba,
    pub code_str: Rgba,
    pub code_var: Rgba,
    pub code_comment: Rgba,
    pub code_num: Rgba,

    pub scrim: Rgba,
}

const fn hex(r: u8, g: u8, b: u8) -> Rgba {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

pub fn with_alpha(c: Rgba, alpha: f32) -> Rgba {
    Rgba { a: alpha, ..c }
}

pub fn accent_swatch(name: &str, palette: &ForgePalette) -> Option<Rgba> {
    AccentColor::from_storage_key(name).and_then(|accent| accent.palette_swatch(palette))
}

const TOKYO_NIGHT_FLAMINGO: Rgba = hex(0xff, 0x79, 0xc6);
const LATTE_FLAMINGO: Rgba = hex(0xdd, 0x78, 0x78);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AccentColor {
    Red,
    Peach,
    Yellow,
    Green,
    Sky,
    #[default]
    Mauve,
    Flamingo,
}

impl AccentColor {
    pub const ALL: [AccentColor; 7] = [
        AccentColor::Red,
        AccentColor::Peach,
        AccentColor::Yellow,
        AccentColor::Green,
        AccentColor::Sky,
        AccentColor::Mauve,
        AccentColor::Flamingo,
    ];

    pub fn storage_key(self) -> &'static str {
        match self {
            AccentColor::Red => "red",
            AccentColor::Peach => "peach",
            AccentColor::Yellow => "yellow",
            AccentColor::Green => "green",
            AccentColor::Sky => "sky",
            AccentColor::Mauve => "mauve",
            AccentColor::Flamingo => "flamingo",
        }
    }

    pub fn from_storage_key(key: &str) -> Option<AccentColor> {
        AccentColor::ALL
            .into_iter()
            .find(|accent| accent.storage_key() == key)
    }

    fn palette_swatch(self, palette: &ForgePalette) -> Option<Rgba> {
        match self {
            AccentColor::Red => Some(palette.danger),
            AccentColor::Peach => Some(palette.accent_peach),
            AccentColor::Yellow => Some(palette.warning),
            AccentColor::Green => Some(palette.success),
            AccentColor::Sky => Some(palette.info),
            AccentColor::Mauve => Some(palette.accent_mauve),
            AccentColor::Flamingo => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeId {
    #[default]
    ForgeDefault,
    TokyoNight,
    Latte,
}

impl ThemeId {
    pub const ALL: [ThemeId; 3] = [ThemeId::ForgeDefault, ThemeId::TokyoNight, ThemeId::Latte];

    pub fn storage_key(self) -> &'static str {
        match self {
            ThemeId::ForgeDefault => "forge_default",
            ThemeId::TokyoNight => "tokyo_night",
            ThemeId::Latte => "latte",
        }
    }

    pub fn from_storage_key(key: &str) -> Option<ThemeId> {
        match key {
            "forge_default" => Some(ThemeId::ForgeDefault),
            "tokyo_night" => Some(ThemeId::TokyoNight),
            "latte" => Some(ThemeId::Latte),
            _ => None,
        }
    }

    pub fn palette(self) -> ForgePalette {
        match self {
            ThemeId::ForgeDefault => FORGE_DEFAULT,
            ThemeId::TokyoNight => TOKYO_NIGHT,
            ThemeId::Latte => LATTE,
        }
    }

    pub fn accent(self, accent: AccentColor) -> Rgba {
        let palette = self.palette();
        accent.palette_swatch(&palette).unwrap_or(match self {
            ThemeId::ForgeDefault => palette.accent_pink_light,
            ThemeId::TokyoNight => TOKYO_NIGHT_FLAMINGO,
            ThemeId::Latte => LATTE_FLAMINGO,
        })
    }

    pub fn accented_palette(self, accent: AccentColor) -> ForgePalette {
        let color = self.accent(accent);
        ForgePalette {
            brand: color,
            border_active: color,
            ..self.palette()
        }
    }
}

pub const FORGE_DEFAULT: ForgePalette = ForgePalette {
    base: hex(0x1a, 0x18, 0x25),
    shell: hex(0x13, 0x10, 0x20),
    elevated: hex(0x22, 0x1f, 0x30),

    text_primary: hex(0xf0, 0xee, 0xf8),
    text_secondary: hex(0xc9, 0xc4, 0xdd),
    text_muted: hex(0x8a, 0x86, 0xa3),
    text_faint: hex(0x6b, 0x68, 0x84),
    text_extreme_faint: hex(0x54, 0x4f, 0x6e),

    border_regular: hex(0x2d, 0x29, 0x40),
    border_input: hex(0x3a, 0x35, 0x52),
    border_active: hex(0xc9, 0xa6, 0xf0),

    surface_overlay: hex(0x2e, 0x29, 0x42),

    brand: hex(0xc9, 0xa6, 0xf0),
    theme_brand: hex(0xc9, 0xa6, 0xf0),
    accent_mauve: hex(0xc9, 0xa6, 0xf0),
    success: hex(0x50, 0xfa, 0x7b),
    warning: hex(0xe0, 0xb8, 0x60),
    info: hex(0x8b, 0xe9, 0xfd),
    danger: hex(0xdc, 0x64, 0x64),
    accent_peach: hex(0xff, 0xb8, 0x6c),
    accent_pink_light: hex(0xff, 0x66, 0xd9),
    accent_teal: hex(0x76, 0xe0, 0xcc),
    disabled: hex(0x6b, 0x68, 0x84),

    platform_twitch: hex(0xc9, 0xa6, 0xf0),
    platform_youtube: hex(0xdc, 0x64, 0x64),
    platform_kick: hex(0x8b, 0xe9, 0xfd),

    code_keyword: hex(0xc9, 0xa6, 0xf0),
    code_fn: hex(0x8b, 0xe9, 0xfd),
    code_str: hex(0x50, 0xfa, 0x7b),
    code_var: hex(0xff, 0xb8, 0x6c),
    code_comment: hex(0x6b, 0x68, 0x84),
    code_num: hex(0xff, 0x66, 0xd9),

    scrim: Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.45,
    },
};

pub(crate) const TOKYO_NIGHT: ForgePalette = ForgePalette {
    base: hex(0x1a, 0x1b, 0x26),
    shell: hex(0x16, 0x16, 0x1e),
    elevated: hex(0x24, 0x28, 0x3b),

    text_primary: hex(0xc0, 0xca, 0xf5),
    text_secondary: hex(0xa9, 0xb1, 0xd6),
    text_muted: hex(0x78, 0x7c, 0x99),
    text_faint: hex(0x56, 0x5f, 0x89),
    text_extreme_faint: hex(0x41, 0x44, 0x58),

    border_regular: hex(0x29, 0x2e, 0x42),
    border_input: hex(0x3b, 0x42, 0x61),
    border_active: hex(0xbb, 0x9a, 0xf7),

    surface_overlay: hex(0x3b, 0x42, 0x61),

    brand: hex(0xbb, 0x9a, 0xf7),
    theme_brand: hex(0xbb, 0x9a, 0xf7),
    accent_mauve: hex(0xbb, 0x9a, 0xf7),
    success: hex(0x9e, 0xce, 0x6a),
    warning: hex(0xe0, 0xaf, 0x68),
    info: hex(0x2a, 0xc3, 0xde),
    danger: hex(0xf7, 0x76, 0x8e),
    accent_peach: hex(0xff, 0x9e, 0x64),
    accent_pink_light: hex(0xbb, 0x9a, 0xf7),
    accent_teal: hex(0x73, 0xda, 0xca),
    disabled: hex(0x56, 0x5f, 0x89),

    platform_twitch: hex(0xbb, 0x9a, 0xf7),
    platform_youtube: hex(0xf7, 0x76, 0x8e),
    platform_kick: hex(0x2a, 0xc3, 0xde),

    code_keyword: hex(0xbb, 0x9a, 0xf7),
    code_fn: hex(0x7a, 0xa2, 0xf7),
    code_str: hex(0x9e, 0xce, 0x6a),
    code_var: hex(0xff, 0x9e, 0x64),
    code_comment: hex(0x56, 0x5f, 0x89),
    code_num: hex(0xff, 0x9e, 0x64),

    scrim: Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.50,
    },
};

pub(crate) const LATTE: ForgePalette = ForgePalette {
    base: hex(0xef, 0xf1, 0xf5),
    shell: hex(0xe6, 0xe9, 0xef),
    elevated: hex(0xff, 0xff, 0xff),

    text_primary: hex(0x4c, 0x4f, 0x69),
    text_secondary: hex(0x5c, 0x5f, 0x77),
    text_muted: hex(0x6c, 0x6f, 0x85),
    text_faint: hex(0x8c, 0x8f, 0xa8),
    text_extreme_faint: hex(0xac, 0xb0, 0xbe),

    border_regular: hex(0xcc, 0xd0, 0xda),
    border_input: hex(0xbc, 0xc0, 0xcc),
    border_active: hex(0x1e, 0x66, 0xf5),

    surface_overlay: hex(0xbc, 0xc0, 0xcc),

    brand: hex(0x1e, 0x66, 0xf5),
    theme_brand: hex(0x1e, 0x66, 0xf5),
    accent_mauve: hex(0x88, 0x39, 0xef),
    success: hex(0x40, 0xa0, 0x2b),
    warning: hex(0xdf, 0x8e, 0x1d),
    info: hex(0x04, 0xa5, 0xe5),
    danger: hex(0xd2, 0x0f, 0x39),
    accent_peach: hex(0xfe, 0x64, 0x0b),
    accent_pink_light: hex(0xea, 0x76, 0xcb),
    accent_teal: hex(0x17, 0x9a, 0x99),
    disabled: hex(0xac, 0xb0, 0xbe),

    platform_twitch: hex(0x1e, 0x66, 0xf5),
    platform_youtube: hex(0xd2, 0x0f, 0x39),
    platform_kick: hex(0x04, 0xa5, 0xe5),

    code_keyword: hex(0x88, 0x39, 0xef),
    code_fn: hex(0x04, 0xa5, 0xe5),
    code_str: hex(0x40, 0xa0, 0x2b),
    code_var: hex(0xfe, 0x64, 0x0b),
    code_comment: hex(0x9c, 0xa0, 0xb0),
    code_num: hex(0xfe, 0x64, 0x0b),

    scrim: Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.35,
    },
};

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn default_palette_keyed_fields_are_distinct_hues() {
        let p = &FORGE_DEFAULT;
        let fields = [
            ("brand", p.brand),
            ("danger", p.danger),
            ("shell", p.shell),
            ("text_primary", p.text_primary),
            ("text_secondary", p.text_secondary),
            ("text_muted", p.text_muted),
            ("border_regular", p.border_regular),
            ("border_input", p.border_input),
            ("surface_overlay", p.surface_overlay),
            ("text_faint", p.text_faint),
        ];
        for (index, (first_name, first)) in fields.iter().enumerate() {
            for (second_name, second) in &fields[index + 1..] {
                assert_ne!(first, second, "{first_name} and {second_name}");
            }
        }
    }

    mod accent {
        use super::*;

        #[test]
        fn paints_brand_with_active_border_in_theme_color() {
            for theme in ThemeId::ALL {
                for accent in AccentColor::ALL {
                    let accented = theme.accented_palette(accent);
                    let expected = theme.accent(accent);

                    assert_eq!(
                        (accented.brand, accented.border_active),
                        (expected, expected),
                        "{theme:?} {accent:?}"
                    );
                }
            }
        }

        #[test]
        fn leaves_every_other_palette_field_untouched() {
            for theme in ThemeId::ALL {
                let base = theme.palette();
                for accent in AccentColor::ALL {
                    let accented = theme.accented_palette(accent);
                    let without_accent = ForgePalette {
                        brand: base.brand,
                        border_active: base.border_active,
                        ..accented
                    };

                    assert_eq!(without_accent, base, "{theme:?} {accent:?}");
                }
            }
        }

        #[test]
        fn paints_distinct_swatch_in_every_theme() {
            for theme in ThemeId::ALL {
                for (index, accent) in AccentColor::ALL.iter().enumerate() {
                    for other in AccentColor::ALL.iter().skip(index + 1) {
                        assert_ne!(
                            theme.accent(*accent),
                            theme.accent(*other),
                            "{theme:?}: {accent:?} and {other:?} paint the same swatch"
                        );
                    }
                }
            }
        }

        #[test]
        fn default_keeps_dark_themes_as_shipped() {
            for theme in [ThemeId::ForgeDefault, ThemeId::TokyoNight] {
                assert_eq!(
                    theme.accented_palette(AccentColor::default()),
                    theme.palette(),
                    "{theme:?}"
                );
            }
        }
    }

    mod category_swatch {
        use super::*;

        #[test]
        fn ignores_accent() {
            for theme in ThemeId::ALL {
                let base = theme.palette();
                for accent in AccentColor::ALL {
                    let accented = theme.accented_palette(accent);
                    for name in ["mauve", "sky", "green", "peach", "yellow", "red"] {
                        assert_eq!(
                            accent_swatch(name, &accented),
                            accent_swatch(name, &base),
                            "{theme:?} {accent:?} {name}"
                        );
                    }
                }
            }
        }

        #[test]
        fn mauve_is_theme_mauve_whatever_accent() {
            for theme in ThemeId::ALL {
                for accent in AccentColor::ALL {
                    assert_eq!(
                        accent_swatch("mauve", &theme.accented_palette(accent)),
                        Some(theme.accent(AccentColor::Mauve)),
                        "{theme:?} {accent:?}"
                    );
                }
            }
        }
    }

    mod storage_key {
        use super::*;

        #[test]
        fn round_trips_every_accent() {
            for accent in AccentColor::ALL {
                assert_eq!(
                    AccentColor::from_storage_key(accent.storage_key()),
                    Some(accent)
                );
            }
        }

        #[rstest]
        #[case::empty("")]
        #[case::capitalised("Mauve")]
        #[case::upper_case("MAUVE")]
        #[case::unknown("purple")]
        #[case::leading_space(" red")]
        #[case::trailing_space("red ")]
        #[case::unlisted("pink")]
        fn rejects_non_canonical_key(#[case] bad: &str) {
            assert_eq!(AccentColor::from_storage_key(bad), None);
        }
    }
}
