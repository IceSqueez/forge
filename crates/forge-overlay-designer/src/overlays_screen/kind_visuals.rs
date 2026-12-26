use forge_components::{ForgePalette, Icon};
use forge_overlay::{OverlayKindRegistry, PreviewAccent, effective_overlay_config};
use forge_storage::OverlayDefinition;
use forge_types::{MessageCode, MessageRef, NamesLanguage};
use gpui::{Rgba, rgb};

use forge_ui_base::resolve_message;

pub(super) struct KindVisuals {
    pub(super) icon: Icon,
    pub(super) accent: Rgba,
    pub(super) page_accent: Rgba,
    pub(super) label: Option<String>,
}

impl KindVisuals {
    pub(super) fn is_available(&self) -> bool {
        self.label.is_some()
    }
}

pub(super) fn accent_color(accent: PreviewAccent) -> Rgba {
    let [red, green, blue] = accent.channels();
    rgb(u32::from_be_bytes([0, red, green, blue]))
}

fn chrome_accent(accent: PreviewAccent, palette: &ForgePalette) -> Rgba {
    accent
        .name()
        .and_then(|name| forge_components::accent_swatch(name, palette))
        .unwrap_or_else(|| accent_color(accent))
}

pub(super) fn kind_visuals(
    definition: &OverlayDefinition,
    registry: &OverlayKindRegistry,
    palette: &ForgePalette,
) -> KindVisuals {
    let Some(descriptor) = registry.get(&definition.kind_id) else {
        return KindVisuals {
            icon: Icon::AlertTriangle,
            accent: palette.text_faint,
            page_accent: palette.text_faint,
            label: None,
        };
    };
    let effective = effective_overlay_config(descriptor, &definition.config);
    let accent = descriptor
        .preview(&effective, NamesLanguage::default())
        .border_color;
    KindVisuals {
        icon: Icon::from_name(descriptor.icon_name()),
        accent: chrome_accent(accent, palette),
        page_accent: accent_color(accent),
        label: Some(kind_text(descriptor.label())),
    }
}

pub(super) fn kind_text(code: MessageCode) -> String {
    resolve_message(&MessageRef::from(code)).inline()
}
