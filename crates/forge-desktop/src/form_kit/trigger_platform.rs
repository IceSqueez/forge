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
