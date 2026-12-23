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
