use forge_host::integration_catalog::{chat_declaration, declaration_of};
use forge_types::{IntegrationId, PlatformId};
use gpui::SharedString;

pub(crate) fn integration_name(id: &IntegrationId) -> SharedString {
    match declaration_of(id) {
        Some(declaration) => SharedString::new_static(declaration.brand_name),
        None => SharedString::from(id.as_str().to_owned()),
    }
}

pub(crate) fn platform_display_name(platform: PlatformId) -> &'static str {
    chat_declaration(platform).brand_name
}
