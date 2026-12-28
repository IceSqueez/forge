use crate::platform_visuals::platform_color;
use forge_components::{ForgePalette, Icon, tr};
use forge_host::{declaration_of, declarations};
use forge_platform_core::{
    CatalogLabel, ConnectionStripMark, IntegrationCategory, IntegrationIdentity, IntegrationNotice,
    IntegrationTint, NoticeKind, NoticeSurface, SignInTexts, TileMark,
};
use forge_types::{IntegrationId, MessageCode, MessageRef, PlatformId};
use forge_ui_base::resolve_message;
use gpui::Rgba;

use crate::hub_card::HubTileGlyph;
use forge_ui_base::Screen;

pub struct CoreFeature {
    pub key: &'static str,
    pub category: IntegrationCategory,
    pub name_key: &'static str,
    pub description_key: &'static str,
    pub glyph: Icon,
    pub tint: IntegrationTint,
    pub screen: Screen,
}

pub fn core_features() -> [CoreFeature; 4] {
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

pub struct IntegrationLook {
    pub letter: Option<&'static str>,
    pub glyph: Icon,
    pub tint: Rgba,
}

impl IntegrationLook {
    pub fn tile_glyph(&self) -> HubTileGlyph {
        match self.letter {
            Some(letter) => HubTileGlyph::Letter(letter.into()),
            None => HubTileGlyph::Icon(self.glyph),
        }
    }
}

pub fn tint_color(tint: IntegrationTint, palette: &ForgePalette) -> Rgba {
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

pub fn catalog_text(label: CatalogLabel) -> String {
    match label {
        CatalogLabel::Brand(name) => name.to_owned(),
        CatalogLabel::Localized(key) => tr!(key),
    }
}

pub fn connection_roster() -> Vec<IntegrationId> {
    declarations()
        .into_iter()
        .filter(|declaration| declaration.connection_strip.is_some())
        .map(|declaration| declaration.id)
        .collect()
}

pub fn connection_strip_mark(id: &IntegrationId) -> Option<ConnectionStripMark> {
    declaration_of(id)?.connection_strip
}

pub fn identity_of(id: &IntegrationId) -> Option<IntegrationIdentity> {
    declaration_of(id).map(|declaration| declaration.identity)
}

pub fn look_of(id: &IntegrationId, palette: &ForgePalette) -> IntegrationLook {
    match identity_of(id) {
        Some(identity) => IntegrationLook {
            letter: (identity.tile_mark == TileMark::Monogram).then_some(identity.monogram),
            glyph: Icon::from_name(identity.icon),
            tint: tint_color(identity.accent, palette),
        },
        None => IntegrationLook {
            letter: None,
            glyph: Icon::Plug,
            tint: palette.text_muted,
        },
    }
}

pub fn detail_warning_of(id: &IntegrationId) -> Option<IntegrationNotice> {
    notices_of(id, NoticeSurface::Detail)
        .into_iter()
        .find(|notice| notice.kind == NoticeKind::Warning)
}

pub fn notices_of(id: &IntegrationId, surface: NoticeSurface) -> Vec<IntegrationNotice> {
    declaration_of(id).map_or_else(Vec::new, |declaration| {
        declaration.notices_on(surface).cloned().collect()
    })
}

pub fn sign_in_texts_of(id: &IntegrationId) -> Option<SignInTexts> {
    declaration_of(id)?.sign_in_texts
}

pub fn notice_text(notice: &IntegrationNotice) -> String {
    notice
        .body
        .iter()
        .map(|segment| message_text(segment.text()))
        .collect()
}

pub fn notice_summary(notice: &IntegrationNotice) -> String {
    notice
        .summary
        .as_ref()
        .map_or_else(|| notice_text(notice), message_text)
}

fn message_text(code: &MessageCode) -> String {
    resolve_message(&MessageRef::from(code.clone())).primary
}

pub fn chat_platform_of(id: &IntegrationId) -> Option<PlatformId> {
    declaration_of(id)?.chat_platform()
}

pub fn activity_key(id: &IntegrationId) -> String {
    format!("integration_activity_{id}")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_components::FORGE_DEFAULT;

    use super::*;

    #[test]
    fn every_declaration_sits_in_displayed_category() {
        let placed = declarations()
            .into_iter()
            .map(|declaration| (declaration.id.to_string(), declaration.category))
            .chain(
                core_features()
                    .into_iter()
                    .map(|feature| (feature.key.to_owned(), feature.category)),
            );
        for (name, category) in placed {
            assert!(
                IntegrationCategory::DISPLAY_ORDER.contains(&category),
                "{name} is filed under {}, which the hub and sidebar never render",
                category.key()
            );
        }
    }

    mod declaration_of {
        use super::*;

        #[test]
        fn finds_each_declared_id() {
            for declaration in declarations() {
                assert_eq!(
                    declaration_of(&declaration.id).map(|found| found.brand_name),
                    Some(declaration.brand_name),
                    "{}",
                    declaration.id
                );
            }
        }

        #[test]
        fn returns_none_for_undeclared_id() {
            assert!(declaration_of(&IntegrationId::new("trovo")).is_none());
        }
    }

    #[test]
    fn every_declared_glyph_names_known_icon() {
        for declaration in declarations() {
            assert!(
                Icon::named(declaration.identity.icon).is_some(),
                "{}: {}",
                declaration.id,
                declaration.identity.icon
            );
        }
    }

    #[test]
    fn every_declared_monogram_is_one_uppercase_letter() {
        for declaration in declarations() {
            let mut letters = declaration.identity.monogram.chars();
            assert!(
                letters.next().is_some_and(char::is_uppercase) && letters.next().is_none(),
                "{}: {:?}",
                declaration.id,
                declaration.identity.monogram
            );
        }
    }

    #[test]
    fn chat_platform_of_routes_only_oauth_platforms() {
        let routed: Vec<_> = declarations()
            .iter()
            .filter_map(|declaration| {
                Some((
                    declaration.id.to_string(),
                    chat_platform_of(&declaration.id)?,
                ))
            })
            .collect();
        assert_eq!(
            routed,
            [
                ("twitch".to_owned(), PlatformId::Twitch),
                ("youtube".to_owned(), PlatformId::YouTube),
                ("kick".to_owned(), PlatformId::Kick),
            ]
        );
    }

    #[test]
    fn detail_warning_is_declared_only_for_kick() {
        let declared: Vec<_> = declarations()
            .into_iter()
            .filter(|declaration| detail_warning_of(&declaration.id).is_some())
            .map(|declaration| declaration.id.to_string())
            .collect();
        assert_eq!(declared, ["kick"]);
    }

    #[test]
    fn connection_roster_leaves_out_input_device() {
        assert!(!connection_roster().contains(&IntegrationId::from_static("midi")));
    }

    #[test]
    fn look_of_pairs_mark_glyph_with_tint_for_every_declaration() {
        let looks: BTreeMap<String, _> = declarations()
            .into_iter()
            .map(|declaration| {
                let look = look_of(&declaration.id, &FORGE_DEFAULT);
                (
                    declaration.id.to_string(),
                    (look.letter, look.glyph, look.tint),
                )
            })
            .collect();
        let expected = BTreeMap::from(
            [
                (
                    "twitch",
                    Some("T"),
                    Icon::Broadcast,
                    FORGE_DEFAULT.platform_twitch,
                ),
                (
                    "youtube",
                    Some("Y"),
                    Icon::Broadcast,
                    FORGE_DEFAULT.platform_youtube,
                ),
                (
                    "kick",
                    Some("K"),
                    Icon::Broadcast,
                    FORGE_DEFAULT.platform_kick,
                ),
                (
                    "donatello",
                    Some("D"),
                    Icon::Coin,
                    FORGE_DEFAULT.accent_pink_light,
                ),
                (
                    "monobank",
                    Some("M"),
                    Icon::Coin,
                    FORGE_DEFAULT.text_secondary,
                ),
                ("obs", None, Icon::Broadcast, FORGE_DEFAULT.success),
                ("vtube", None, Icon::MoodTongue, FORGE_DEFAULT.warning),
                (
                    "discord",
                    None,
                    Icon::BrandDiscord,
                    FORGE_DEFAULT.theme_brand,
                ),
                ("midi", None, Icon::Piano, FORGE_DEFAULT.info),
                ("hotkey", None, Icon::Keyboard, FORGE_DEFAULT.success),
            ]
            .map(|(id, letter, glyph, tint)| (id.to_owned(), (letter, glyph, tint))),
        );

        assert_eq!(looks, expected);
    }

    mod undeclared_id {
        use super::*;

        fn unknown() -> IntegrationId {
            IntegrationId::new("trovo")
        }

        #[test]
        fn gets_neutral_look() {
            let look = look_of(&unknown(), &FORGE_DEFAULT);

            assert_eq!(
                (look.letter, look.glyph, look.tint),
                (None, Icon::Plug, FORGE_DEFAULT.text_muted)
            );
        }

        #[test]
        fn has_no_chat_platform() {
            assert_eq!(chat_platform_of(&unknown()), None);
        }

        #[test]
        fn has_no_detail_warning() {
            assert_eq!(detail_warning_of(&unknown()), None);
        }
    }
}
