use forge_types::IntegrationId;

use crate::HomeStats;

pub fn home_connections(stats: &HomeStats) -> Vec<(IntegrationId, bool)> {
    stats.enabled_connections(|_| true).connections
}

pub fn home_connected_count(stats: &HomeStats) -> usize {
    stats.enabled_connections(|_| true).connected
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;
    use forge_types::{COMMON_MESSAGES, MessageCatalog};

    pub(crate) use forge_audio_screens::test_support::alias_shape;
    pub(crate) use forge_bus::NullEventLogRepo;
    pub(crate) use forge_host::test_support::{
        StubActions, alive_tasks, pump, pump_until, runtime, sandboxed_provider, spawn_speak_queue,
        stub_action_engine, stub_catalog, within_hang_guard,
    };
    pub(crate) use forge_integration_lifecycle::test_support::start_failure;
    pub(crate) use forge_integration_presence::test_support::switch_lifecycle;
    pub(crate) use forge_registry::{Declares, StubTrigger};
    pub(crate) use forge_ui_base::test_support::{
        ClickArea, FORMAT_ISOLATES, click_outside_the_list, click_until, install_presentation,
        open_under_root, quiet_bus, settle_focus, settle_runtime_work, settle_until,
        settle_until_tasks_drain_to,
    };

    use crate::{EventCategories, locale_fragment};

    const PRODUCER_CATALOGS: [MessageCatalog; 6] = [
        COMMON_MESSAGES,
        forge_ui_base::REPO_MESSAGES,
        forge_integration_lifecycle::LIFECYCLE_MESSAGES,
        forge_registry::CONDITION_MESSAGES,
        forge_registry::CONFIG_MESSAGES,
        forge_engine::ENGINE_MESSAGES,
    ];

    fn own_catalogs(lang: Language) -> Vec<&'static str> {
        [
            locale_fragment(lang),
            forge_ui_base::locale_fragment(lang),
            forge_binding_capture::locale_fragment(lang),
            forge_integration_presence::locale_fragment(lang),
            forge_form_kit::locale_fragment(lang),
            forge_run_kit::locale_fragment(lang),
            forge_audio_screens::locale_fragment(lang),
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

    pub(crate) fn platform_event_catalog() -> EventCategories {
        EventCategories::from_registry(&forge_host::test_support::chat_platform_triggers())
    }
}
