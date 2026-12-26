use std::sync::OnceLock;

use forge_platform_core::IntegrationDeclaration;
use forge_types::{IntegrationId, PlatformId};
use gpui::SharedString;

static DECLARATIONS: OnceLock<Vec<IntegrationDeclaration>> = OnceLock::new();

pub fn install_integration_declarations(
    declarations: impl IntoIterator<Item = IntegrationDeclaration>,
) {
    DECLARATIONS.get_or_init(|| declarations.into_iter().collect());
}

fn installed() -> &'static [IntegrationDeclaration] {
    DECLARATIONS.get().map_or(&[], Vec::as_slice)
}

pub fn integration_name(id: &IntegrationId) -> SharedString {
    match installed().iter().find(|declaration| &declaration.id == id) {
        Some(declaration) => SharedString::new_static(declaration.brand_name),
        None => SharedString::from(id.as_str().to_owned()),
    }
}

pub fn platform_display_name(platform: PlatformId) -> &'static str {
    installed()
        .iter()
        .find(|declaration| declaration.chat_platform() == Some(platform))
        .map_or_else(|| platform.as_str(), |declaration| declaration.brand_name)
}
