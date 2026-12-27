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

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use forge_components::ThemeId;
    use forge_overlay::config::{
        ACCENT, ACCENT_MAUVE_HEX, ACCENT_SKY, ACCENT_SKY_HEX, BORDER_COLOR, TEXT_COLOR,
    };
    use forge_overlay::hex_color_channels;
    use forge_overlay::{OverlayConfig, register_builtin_kinds};
    use forge_storage::OverlayId;
    use forge_types::OverlayCredential;
    use forge_types::Variant;
    use time::OffsetDateTime;

    use super::*;

    const ACCENTS: [PreviewAccent; 6] = [
        PreviewAccent::Mauve,
        PreviewAccent::Sky,
        PreviewAccent::Green,
        PreviewAccent::Peach,
        PreviewAccent::Yellow,
        PreviewAccent::Red,
    ];

    fn registry() -> OverlayKindRegistry {
        let mut reg = OverlayKindRegistry::new();
        register_builtin_kinds(&mut reg).expect("the builtin overlay kinds register");
        reg
    }

    fn definition(kind_id: &str) -> OverlayDefinition {
        OverlayDefinition {
            id: OverlayId::new("stage-alerts"),
            display_name: "Stage alerts".to_owned(),
            kind_id: kind_id.to_owned(),
            enabled: true,
            position: 0,
            config: Default::default(),
            config_schema_version: 1,
            generator_version: 1,
            source_overrides: Vec::new(),
            credential: OverlayCredential::new("token"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn alert_with(key: &str, value: &str) -> OverlayDefinition {
        let mut alert = definition("overlay.alert");
        alert.config = OverlayConfig::from([(key.to_owned(), Variant::String(value.to_owned()))]);
        alert
    }

    fn hex_rgba(hex: &str) -> Rgba {
        let [red, green, blue] = hex_color_channels(hex).expect("a valid accent hex");
        rgb(u32::from_be_bytes([0, red, green, blue]))
    }

    mod kind_icon {
        use super::*;

        #[test]
        fn resolves_to_carried_glyph_for_every_kind() {
            let fallbacks: Vec<String> = registry()
                .all()
                .filter(|descriptor| Icon::from_name(descriptor.icon_name()) == Icon::InfoCircle)
                .map(|descriptor| descriptor.id().to_owned())
                .collect();

            assert_eq!(fallbacks, Vec::<String>::new());
        }

        #[test]
        fn differs_between_kinds() {
            let registry = registry();
            let icons: Vec<Icon> = registry
                .all()
                .map(|descriptor| Icon::from_name(descriptor.icon_name()))
                .collect();

            let distinct: HashSet<&Icon> = icons.iter().collect();

            assert_eq!(distinct.len(), icons.len());
        }
    }

    mod chrome_accent {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::forge_default(ThemeId::ForgeDefault)]
        #[case::tokyo_night(ThemeId::TokyoNight)]
        #[case::latte(ThemeId::Latte)]
        fn tints_custom_accent_with_own_color(#[case] theme: ThemeId) {
            let custom = PreviewAccent::Custom([0x10, 0x20, 0x30]);

            assert_eq!(
                chrome_accent(custom, &theme.palette()),
                accent_color(custom)
            );
        }

        #[rstest]
        #[case::forge_default(ThemeId::ForgeDefault)]
        #[case::tokyo_night(ThemeId::TokyoNight)]
        #[case::latte(ThemeId::Latte)]
        fn tints_each_named_accent_distinctly(#[case] theme: ThemeId) {
            let palette = theme.palette();
            let tints: Vec<Rgba> = ACCENTS
                .iter()
                .map(|accent| chrome_accent(*accent, &palette))
                .collect();

            let clashes = tints
                .iter()
                .enumerate()
                .flat_map(|(at, tint)| tints[at + 1..].iter().filter(move |other| *other == tint))
                .count();

            assert_eq!(clashes, 0);
        }
    }

    mod page_accent {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::border_color(BORDER_COLOR, ACCENT_SKY_HEX)]
        #[case::legacy_accent(ACCENT, ACCENT_SKY_HEX)]
        #[case::ignores_text_color(TEXT_COLOR, ACCENT_MAUVE_HEX)]
        fn follows_effective_border_color(#[case] key: &str, #[case] painted: &str) {
            let palette = ThemeId::default().palette();

            let visuals = kind_visuals(&alert_with(key, ACCENT_SKY), &registry(), &palette);

            assert_eq!(visuals.page_accent, hex_rgba(painted));
        }
    }

    mod availability {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::alert("overlay.alert", Some("Alert"))]
        #[case::ticker("overlay.ticker", Some("Ticker"))]
        #[case::unknown_kind("overlay.written.by.a.newer.build", None)]
        #[case::empty_kind("", None)]
        fn labels_only_registered_kinds(#[case] kind_id: &str, #[case] expected: Option<&str>) {
            crate::test_support::install_language(forge_storage::Language::En);
            let palette = ThemeId::default().palette();

            let visuals = kind_visuals(&definition(kind_id), &registry(), &palette);

            assert_eq!(visuals.label.as_deref(), expected);
        }

        #[rstest]
        #[case::registered("overlay.alert", true)]
        #[case::unknown_kind("overlay.written.by.a.newer.build", false)]
        fn marks_unavailable_without_registered_kind(
            #[case] kind_id: &str,
            #[case] expected: bool,
        ) {
            let palette = ThemeId::default().palette();

            let visuals = kind_visuals(&definition(kind_id), &registry(), &palette);

            assert_eq!(visuals.is_available(), expected);
        }
    }
}
