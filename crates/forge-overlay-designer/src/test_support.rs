use forge_overlay::OverlayError;
use forge_overlay_delivery::OverlayDeliveryError;
use forge_ui_base::RepoFailure;

pub fn delivery_failure(error: OverlayDeliveryError) -> RepoFailure {
    crate::overlays_screen::delivery_failure::delivery_failure(error)
}

pub fn overlay_failure(error: &OverlayError) -> RepoFailure {
    crate::overlays_screen::delivery_failure::overlay_failure(error)
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;
    use forge_types::{COMMON_MESSAGES, MessageCatalog};

    pub(crate) use forge_bus::NullEventLogRepo;
    pub(crate) use forge_host::test_support::{
        NeutralOverlaySamples, NoOverlayPages, StubActions, StubHistory, TestBackend,
        overlay_definition, pump, pump_until, runtime, test_backend,
    };
    pub(crate) use forge_registry::{Declares, StubTrigger, trigger_registry};
    pub(crate) use forge_storage::test_support::trigger_of;
    pub(crate) use forge_test_support::action_running;
    pub(crate) use forge_ui_base::test_support::{FORMAT_ISOLATES, click_selector, error_toasts};

    use crate::{OVERLAY_DESIGNER_MESSAGES, locale_fragment};

    const PRODUCER_CATALOGS: [MessageCatalog; 14] = [
        COMMON_MESSAGES,
        forge_ui_base::REPO_MESSAGES,
        forge_integration_lifecycle::LIFECYCLE_MESSAGES,
        forge_registry::CONDITION_MESSAGES,
        forge_registry::CONFIG_MESSAGES,
        forge_engine::ENGINE_MESSAGES,
        forge_run_kit::SCRIPT_MESSAGES,
        forge_soundboard::vocabulary::messages::SOUNDBOARD_MESSAGES,
        forge_speak_queue::vocabulary::messages::SPEAK_MESSAGES,
        forge_speech_dispatch::SPEECH_MESSAGES,
        forge_overlay::OVERLAY_MESSAGES,
        forge_overlay_delivery::OVERLAY_DELIVERY_MESSAGES,
        forge_server_console::SERVER_CONSOLE_MESSAGES,
        OVERLAY_DESIGNER_MESSAGES,
    ];

    fn own_catalogs(lang: Language) -> Vec<&'static str> {
        [
            locale_fragment(lang),
            forge_ui_base::locale_fragment(lang),
            forge_integration_presence::locale_fragment(lang),
            forge_form_kit::locale_fragment(lang),
            forge_run_kit::locale_fragment(lang),
            forge_server_console::locale_fragment(lang),
        ]
        .into_iter()
        .chain(
            PRODUCER_CATALOGS
                .iter()
                .chain(forge_host::integration_catalog::INTEGRATION_MESSAGE_CATALOGS)
                .map(|catalog| match lang {
                    Language::En => catalog.en_ftl,
                    Language::Uk => catalog.uk_ftl,
                }),
        )
        .collect()
    }

    pub(crate) fn install_language(lang: Language) {
        forge_ui_base::install_integration_declarations(
            forge_host::integration_catalog::declarations(),
        );
        forge_components::install_thread_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
        );
    }

    pub(crate) fn message_in(lang: Language, key: &str) -> String {
        forge_components::resolve_in_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
            key,
        )
    }
}
