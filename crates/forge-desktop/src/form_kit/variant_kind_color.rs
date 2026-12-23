use forge_components::ForgePalette;
use forge_types::VariantKind;
use gpui::Rgba;

pub(crate) fn variant_kind_color(kind: VariantKind, palette: &ForgePalette) -> Rgba {
    match kind {
        VariantKind::Int => palette.info,
        VariantKind::Float => palette.accent_peach,
        VariantKind::Bool => palette.danger,
        VariantKind::String => palette.success,
        VariantKind::Datetime => palette.accent_teal,
        VariantKind::Array => palette.theme_brand,
        VariantKind::Object => palette.accent_pink_light,
    }
}

#[cfg(test)]
mod tests {
    use forge_components::{AccentColor, ThemeId};

    use super::*;

    #[test]
    fn variant_type_colors_do_not_follow_the_accent() {
        for theme in ThemeId::ALL {
            let base = theme.palette();
            for accent in AccentColor::ALL {
                let accented = theme.accented_palette(accent);
                for kind in VariantKind::ALL {
                    assert_eq!(
                        variant_kind_color(kind, &accented),
                        variant_kind_color(kind, &base),
                        "{theme:?} {accent:?} {kind:?}"
                    );
                }
            }
        }
    }
}
