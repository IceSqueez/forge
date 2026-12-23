use crate::integration_presence::platform_visuals::platform_color;
use forge_components::{ForgePalette, Icon, tr};
use forge_host::integration_catalog::{declaration_of, declarations};
use forge_platform_core::{
    CatalogLabel, ConnectionStripMark, IntegrationCategory, IntegrationDisclaimer,
    IntegrationIdentity, IntegrationTint, TileMark,
};
use forge_types::{IntegrationId, PlatformId};
use gpui::Rgba;

use crate::integration_presence::hub_card::HubTileGlyph;
use crate::ui_base::navigation::Screen;

pub(crate) struct CoreFeature {
    pub(crate) key: &'static str,
    pub(crate) category: IntegrationCategory,
    pub(crate) name_key: &'static str,
    pub(crate) description_key: &'static str,
    pub(crate) glyph: Icon,
    pub(crate) tint: IntegrationTint,
    pub(crate) screen: Screen,
}

pub(crate) fn core_features() -> [CoreFeature; 4] {
    [
        CoreFeature {
            key: "tts",
            category: IntegrationCategory::AUDIO,
            name_key: "nav_item_tts",
            description_key: "integration_core_tts_description",
            glyph: Icon::Message2Share,
            tint: IntegrationTint::AccentTeal,
            screen: Screen::Tts(None),
        },
        CoreFeature {
            key: "soundboard",
            category: IntegrationCategory::AUDIO,
            name_key: "nav_item_soundboard",
            description_key: "integration_core_soundboard_description",
            glyph: Icon::Music,
            tint: IntegrationTint::AccentPeach,
            screen: Screen::Soundboard,
        },
        CoreFeature {
            key: "overlays",
            category: IntegrationCategory::TOOLS,
            name_key: "nav_item_overlays",
            description_key: "integration_core_overlays_description",
            glyph: Icon::Browser,
            tint: IntegrationTint::AccentPinkLight,
            screen: Screen::Overlays,
        },
        CoreFeature {
            key: "server",
            category: IntegrationCategory::TOOLS,
            name_key: "nav_item_ws_server",
            description_key: "integration_core_server_description",
            glyph: Icon::Network,
            tint: IntegrationTint::Info,
            screen: Screen::Server,
        },
    ]
}

pub(crate) struct IntegrationLook {
    pub(crate) letter: Option<&'static str>,
    pub(crate) glyph: Icon,
    pub(crate) tint: Rgba,
}

impl IntegrationLook {
    pub(crate) fn tile_glyph(&self) -> HubTileGlyph {
        match self.letter {
            Some(letter) => HubTileGlyph::Letter(letter.into()),
            None => HubTileGlyph::Icon(self.glyph),
        }
    }
}

pub(crate) fn tint_color(tint: IntegrationTint, palette: &ForgePalette) -> Rgba {
    match tint {
        IntegrationTint::PlatformBrand(platform) => platform_color(platform, palette),
        IntegrationTint::ThemeBrand => palette.theme_brand,
        IntegrationTint::AccentPinkLight => palette.accent_pink_light,
        IntegrationTint::AccentTeal => palette.accent_teal,
        IntegrationTint::AccentPeach => palette.accent_peach,
        IntegrationTint::TextSecondary => palette.text_secondary,
        IntegrationTint::Success => palette.success,
        IntegrationTint::Warning => palette.warning,
        IntegrationTint::Danger => palette.danger,
        IntegrationTint::Info => palette.info,
    }
}

pub(crate) fn catalog_text(label: CatalogLabel) -> String {
    match label {
        CatalogLabel::Brand(name) => name.to_owned(),
        CatalogLabel::Localized(key) => tr!(key),
    }
}

pub(crate) fn connection_roster() -> Vec<IntegrationId> {
    declarations()
        .into_iter()
        .filter(|declaration| declaration.connection_strip.is_some())
        .map(|declaration| declaration.id)
        .collect()
}

pub(crate) fn connection_strip_mark(id: &IntegrationId) -> Option<ConnectionStripMark> {
    declaration_of(id)?.connection_strip
}

pub(crate) fn identity_of(id: &IntegrationId) -> Option<IntegrationIdentity> {
    declaration_of(id).map(|declaration| declaration.identity)
}

pub(crate) fn look_of(id: &IntegrationId, palette: &ForgePalette) -> IntegrationLook {
    match identity_of(id) {
        Some(identity) => IntegrationLook {
            letter: (identity.tile_mark == TileMark::Monogram).then_some(identity.monogram),
            glyph: Icon::from_name(identity.icon),
            tint: tint_color(identity.tile_tint, palette),
        },
        None => IntegrationLook {
            letter: None,
            glyph: Icon::Plug,
            tint: palette.text_muted,
        },
    }
}

pub(crate) fn disclaimer_of(id: &IntegrationId) -> Option<IntegrationDisclaimer> {
    declaration_of(id)?.disclaimer
}

pub(crate) fn chat_platform_of(id: &IntegrationId) -> Option<PlatformId> {
    declaration_of(id)?.chat_platform()
}

pub(crate) fn activity_key(id: &IntegrationId) -> String {
    format!("integration_activity_{id}")
}
