use forge_storage::Language;
use forge_types::MessageCatalog;

pub(crate) use forge_host::test_support::{
    TestBackend, pump, pump_until, runtime, stopped_handle, stopped_server_handle,
    stopped_server_hosting, test_backend,
};
pub(crate) use forge_ui_base::test_support::{FORMAT_ISOLATES, install_presentation};

use crate::{SERVER_CONSOLE_MESSAGES, locale_fragment};

const PRODUCER_CATALOGS: [MessageCatalog; 3] = [
    forge_types::COMMON_MESSAGES,
    forge_ui_base::REPO_MESSAGES,
    SERVER_CONSOLE_MESSAGES,
];

fn own_catalogs(lang: Language) -> Vec<&'static str> {
    [
        locale_fragment(lang),
        forge_ui_base::locale_fragment(lang),
        forge_integration_presence::locale_fragment(lang),
    ]
    .into_iter()
    .chain(PRODUCER_CATALOGS.iter().map(|catalog| match lang {
        Language::En => catalog.en_ftl,
        Language::Uk => catalog.uk_ftl,
    }))
    .collect()
}

pub(crate) fn install_language(lang: Language) {
    forge_ui_base::install_integration_declarations(forge_host::integration_catalog::declarations());
    forge_components::install_thread_language(
        forge_ui_base::catalog_language(lang),
        &own_catalogs(lang),
    );
}
