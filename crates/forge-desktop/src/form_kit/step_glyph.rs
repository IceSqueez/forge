use forge_components::{ForgePalette, Icon};
use forge_registry::{
    CHAT_SEND_KIND_ID, FILE_READ_KIND_ID, GLOBAL_INCREMENT_KIND_ID, GLOBAL_SET_KIND_ID,
    RANDOM_INT_KIND_ID,
};
use forge_storage::SCRIPT_RUN_NAMED_KIND;
use gpui::Rgba;

pub(crate) const UNKNOWN_STEP_ICON: &str = "bolt";

pub(crate) fn step_glyph(
    kind_id: &str,
    fallback_icon: &str,
    fallback_color: Option<Rgba>,
    palette: &ForgePalette,
) -> (Icon, Rgba) {
    let (name, color) = match kind_id {
        FILE_READ_KIND_ID => ("file-text", palette.info),
        RANDOM_INT_KIND_ID => ("dice", palette.danger),
        SCRIPT_RUN_NAMED_KIND => ("code", palette.success),
        GLOBAL_INCREMENT_KIND_ID | GLOBAL_SET_KIND_ID => ("variable", palette.warning),
        CHAT_SEND_KIND_ID => ("send", palette.theme_brand),
        _ => {
            return (
                Icon::from_name(fallback_icon),
                fallback_color.unwrap_or(palette.text_secondary),
            );
        }
    };
    (Icon::from_name(name), color)
}
