use forge_components::{ForgePalette, tr};
use forge_host::{declaration_of, declarations};
use forge_platform_core::IntegrationDeclaration;
use forge_registry::TriggerRegistry;
use forge_types::IntegrationId;
use gpui::Rgba;

use crate::kind_copy::trigger_name;
use forge_integration_presence::{catalog_text, tint_color};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerPlatform {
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

    pub fn ordered() -> Vec<TriggerPlatform> {
        let mut ordered: Vec<TriggerPlatform> = declarations().map(TriggerPlatform::owned).to_vec();
        ordered.extend([
            TriggerPlatform::Donation,
            TriggerPlatform::Timer,
            TriggerPlatform::Script,
            TriggerPlatform::Core,
        ]);
        ordered
    }

    pub fn from_kind_id(kind_id: &str, registry: &TriggerRegistry) -> Option<TriggerPlatform> {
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

    pub fn element_key(&self) -> String {
        match self {
            TriggerPlatform::Owned(declaration) => declaration.id.to_string(),
            TriggerPlatform::Donation => "donation".to_owned(),
            TriggerPlatform::Timer => "timer".to_owned(),
            TriggerPlatform::Script => "script".to_owned(),
            TriggerPlatform::Core => "core".to_owned(),
        }
    }

    pub fn display(&self) -> String {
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

    pub fn dot(&self, palette: &ForgePalette) -> Rgba {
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

pub fn platform_dot_color(
    kind_id: &str,
    registry: &TriggerRegistry,
    palette: &ForgePalette,
) -> Rgba {
    TriggerPlatform::from_kind_id(kind_id, registry)
        .map(|p| p.dot(palette))
        .unwrap_or(palette.info)
}

pub fn platform_kind_line(kind_id: &str, registry: &TriggerRegistry) -> String {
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
    use rstest::rstest;

    use super::*;

    fn owned(id: &str) -> Option<TriggerPlatform> {
        declaration_of(&IntegrationId::new(id)).map(TriggerPlatform::owned)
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

    mod from_kind_id {
        use super::*;

        #[rstest]
        #[case::twitch("twitch.chat", owned("twitch"))]
        #[case::youtube("youtube.super_chat", owned("youtube"))]
        #[case::kick("kick.chat", owned("kick"))]
        #[case::obs("obs.scene_changed", owned("obs"))]
        #[case::vtube("vtube.model_loaded", owned("vtube"))]
        #[case::midi("midi.note_on", owned("midi"))]
        #[case::hotkey("hotkey.pressed", owned("hotkey"))]
        #[case::donation("donation.received", Some(TriggerPlatform::Donation))]
        #[case::timer("timer.tick", Some(TriggerPlatform::Timer))]
        #[case::script("script.exec", Some(TriggerPlatform::Script))]
        #[case::rhai_as_script("rhai.exec", Some(TriggerPlatform::Script))]
        #[case::core("core.startup", Some(TriggerPlatform::Core))]
        #[case::bare_prefix("twitch", owned("twitch"))]
        #[case::wrong_case_prefix("Twitch.chat", None)]
        #[case::empty("", None)]
        fn maps_unregistered_kind_by_prefix(
            #[case] kind_id: &str,
            #[case] expected: Option<TriggerPlatform>,
        ) {
            let registry = TriggerRegistry::new();

            assert_eq!(TriggerPlatform::from_kind_id(kind_id, &registry), expected);
        }

        #[test]
        fn follows_registered_owner_over_prefix() {
            const ELSEWHERE: &str = "elsewhere.changed";
            let mut registry = TriggerRegistry::new();
            registry
                .owned_by(forge_types::IntegrationId::from_static("obs"))
                .register(Box::new(crate::test_support::StubTrigger::new(
                    ELSEWHERE,
                    ELSEWHERE,
                    TriggerCategory::Integration,
                    crate::test_support::Declares::Nothing,
                )))
                .unwrap();

            assert_eq!(
                TriggerPlatform::from_kind_id(ELSEWHERE, &registry),
                owned("obs")
            );
        }
    }

    mod platform_kind_line {
        use super::*;

        #[test]
        fn names_platform_before_trigger_name() {
            crate::test_support::install_language(forge_storage::Language::En);
            let registry = stub_registry(&[("twitch.stub_kind", TriggerCategory::Chat)]);

            assert_eq!(
                platform_kind_line("twitch.stub_kind", &registry)
                    .replace(crate::test_support::FORMAT_ISOLATES, ""),
                "Twitch \u{b7} twitch.stub_kind"
            );
        }

        #[test]
        fn shows_bare_trigger_name_without_platform() {
            crate::test_support::install_language(forge_storage::Language::En);
            let registry = stub_registry(&[("stub.loose", TriggerCategory::Chat)]);

            assert_eq!(platform_kind_line("stub.loose", &registry), "stub.loose");
        }
    }
}
