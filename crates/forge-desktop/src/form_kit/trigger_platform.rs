use forge_components::{ForgePalette, tr};
use forge_host::integration_catalog::{declaration_of, declarations};
use forge_platform_core::IntegrationDeclaration;
use forge_registry::TriggerRegistry;
use forge_types::IntegrationId;
use gpui::Rgba;

use crate::form_kit::kind_copy::trigger_name;
use crate::integration_presence::integration_catalog::{catalog_text, tint_color};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TriggerPlatform {
    Owned(Box<IntegrationDeclaration>),
    Donation,
    Timer,
    Script,
    Core,
}

impl TriggerPlatform {
    fn owned(declaration: IntegrationDeclaration) -> TriggerPlatform {
        TriggerPlatform::Owned(Box::new(declaration))
    }

    pub(crate) fn ordered() -> Vec<TriggerPlatform> {
        let mut ordered: Vec<TriggerPlatform> = declarations().map(TriggerPlatform::owned).to_vec();
        ordered.extend([
            TriggerPlatform::Donation,
            TriggerPlatform::Timer,
            TriggerPlatform::Script,
            TriggerPlatform::Core,
        ]);
        ordered
    }

    pub(crate) fn from_kind_id(
        kind_id: &str,
        registry: &TriggerRegistry,
    ) -> Option<TriggerPlatform> {
        if let Some(declaration) = registry
            .owning_integration(kind_id)
            .and_then(declaration_of)
        {
            return Some(TriggerPlatform::owned(declaration));
        }
        let prefix = kind_id.split('.').next().unwrap_or("");
        match prefix {
            "donation" => Some(TriggerPlatform::Donation),
            "timer" => Some(TriggerPlatform::Timer),
            "script" | "rhai" => Some(TriggerPlatform::Script),
            "core" => Some(TriggerPlatform::Core),
            _ => declaration_of(&IntegrationId::new(prefix)).map(TriggerPlatform::owned),
        }
    }

    pub(crate) fn element_key(&self) -> String {
        match self {
            TriggerPlatform::Owned(declaration) => declaration.id.to_string(),
            TriggerPlatform::Donation => "donation".to_owned(),
            TriggerPlatform::Timer => "timer".to_owned(),
            TriggerPlatform::Script => "script".to_owned(),
            TriggerPlatform::Core => "core".to_owned(),
        }
    }

    pub(crate) fn display(&self) -> String {
        match self {
            TriggerPlatform::Owned(declaration) => {
                catalog_text(declaration.catalog_group.filter_label)
            }
            TriggerPlatform::Donation => tr!("trigger_cat_donations"),
            TriggerPlatform::Timer => tr!("triggers_platform_timer"),
            TriggerPlatform::Script => tr!("triggers_platform_script"),
            TriggerPlatform::Core => tr!("triggers_platform_core"),
        }
    }

    pub(crate) fn dot(&self, palette: &ForgePalette) -> Rgba {
        match self {
            TriggerPlatform::Owned(declaration) => {
                tint_color(declaration.catalog_group.trigger_tint, palette)
            }
            TriggerPlatform::Donation => palette.success,
            TriggerPlatform::Timer => palette.warning,
            TriggerPlatform::Script => palette.accent_peach,
            TriggerPlatform::Core => palette.info,
        }
    }
}

pub(crate) fn platform_dot_color(
    kind_id: &str,
    registry: &TriggerRegistry,
    palette: &ForgePalette,
) -> Rgba {
    TriggerPlatform::from_kind_id(kind_id, registry)
        .map(|p| p.dot(palette))
        .unwrap_or(palette.info)
}

pub(crate) fn platform_kind_line(kind_id: &str, registry: &TriggerRegistry) -> String {
    let kind = registry
        .get(kind_id)
        .map(trigger_name)
        .unwrap_or_else(|| kind_id.to_owned());
    match TriggerPlatform::from_kind_id(kind_id, registry) {
        Some(platform) => {
            let platform = platform.display();
            tr!(
                "triggers_detail_kind_line",
                platform = platform.as_str(),
                kind = kind.as_str()
            )
        }
        None => kind,
    }
}

#[cfg(test)]
mod tests {
    use forge_registry::TriggerCategory;

    use super::*;

    fn owned(id: &str) -> Option<TriggerPlatform> {
        declaration_of(&IntegrationId::new(id)).map(TriggerPlatform::owned)
    }

    #[test]
    fn a_kind_id_outside_the_registry_maps_to_its_source_chip_by_prefix() {
        let registry = TriggerRegistry::new();
        for (kind_id, expected) in [
            ("twitch.chat", owned("twitch")),
            ("youtube.super_chat", owned("youtube")),
            ("kick.chat", owned("kick")),
            ("obs.scene_changed", owned("obs")),
            ("vtube.model_loaded", owned("vtube")),
            ("midi.note_on", owned("midi")),
            ("hotkey.pressed", owned("hotkey")),
            ("donation.received", Some(TriggerPlatform::Donation)),
            ("timer.tick", Some(TriggerPlatform::Timer)),
            ("script.exec", Some(TriggerPlatform::Script)),
            ("rhai.exec", Some(TriggerPlatform::Script)),
            ("core.startup", Some(TriggerPlatform::Core)),
            ("twitch", owned("twitch")),
            ("Twitch.chat", None),
            ("", None),
        ] {
            assert_eq!(
                TriggerPlatform::from_kind_id(kind_id, &registry),
                expected,
                "{kind_id:?}"
            );
        }
    }

    #[test]
    fn a_registered_kind_follows_its_owner_not_its_prefix() {
        const ELSEWHERE: &str = "elsewhere.changed";
        let mut registry = TriggerRegistry::new();
        registry
            .owned_by(forge_obs::OBS_INTEGRATION.id)
            .register(Box::new(crate::test_support::StubTrigger::new(
                ELSEWHERE,
                ELSEWHERE,
                forge_registry::TriggerCategory::Integration,
                crate::test_support::Declares::Nothing,
            )))
            .unwrap();

        assert_eq!(
            TriggerPlatform::from_kind_id(ELSEWHERE, &registry),
            owned("obs")
        );
    }

    #[test]
    fn a_kind_line_names_the_platform_before_the_trigger_name() {
        crate::app::i18n::install_language(forge_storage::Language::En);
        let registry = stub_registry(&[("twitch.stub_kind", TriggerCategory::Chat)]);

        assert_eq!(
            platform_kind_line("twitch.stub_kind", &registry)
                .replace(crate::test_support::FORMAT_ISOLATES, ""),
            "Twitch \u{b7} twitch.stub_kind"
        );
    }

    #[test]
    fn a_kind_line_without_a_platform_is_the_bare_trigger_name() {
        crate::app::i18n::install_language(forge_storage::Language::En);
        let registry = stub_registry(&[("stub.loose", TriggerCategory::Chat)]);

        assert_eq!(platform_kind_line("stub.loose", &registry), "stub.loose");
    }

    #[test]
    fn every_registered_trigger_kind_has_a_source_chip() {
        let mut registry = forge_registry::TriggerRegistry::new();
        forge_runtime::register_core_triggers(&mut registry).unwrap();
        forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
        forge_obs::register_obs_triggers(&mut registry).unwrap();
        forge_vtube::register_vtube_triggers(&mut registry).unwrap();
        forge_midi::register_midi_triggers(&mut registry).unwrap();
        forge_hotkey::register_hotkey_triggers(&mut registry).unwrap();
        forge_platform_youtube::register_youtube_triggers(&mut registry).unwrap();
        forge_platform_kick::register_kick_triggers(&mut registry).unwrap();
        forge_monobank::register_monobank_triggers(&mut registry).unwrap();

        let chipless: Vec<&str> = registry
            .all()
            .map(|descriptor| descriptor.id())
            .filter(|kind_id| TriggerPlatform::from_kind_id(kind_id, &registry).is_none())
            .collect();

        assert!(chipless.is_empty(), "kinds without a chip: {chipless:?}");
    }

    fn stub_registry(kinds: &[(&str, TriggerCategory)]) -> TriggerRegistry {
        crate::test_support::trigger_registry(
            kinds
                .iter()
                .map(|(id, category)| {
                    crate::test_support::StubTrigger::new(
                        id,
                        id,
                        *category,
                        crate::test_support::Declares::Nothing,
                    )
                })
                .collect(),
        )
    }
}
