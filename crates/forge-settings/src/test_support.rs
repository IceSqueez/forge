use forge_storage::Language;
use forge_types::MessageCatalog;

pub(crate) use forge_binding_capture::test_support::stored_shortcut_overrides;
pub(crate) use forge_bus::NullEventLogRepo;
pub(crate) use forge_host::test_support::{
    NeutralOverlaySamples, NoOverlayPages, ReadFault, RecordingSink, SETTINGS_READ_FAILED,
    SETTINGS_WRITE_FAILED, SettingWrite, StubOverlays, TestBackend, alive_tasks,
    audio_router_playing_on, overlay_named, paused_runtime, pump, pump_until, runtime,
    stopped_handle, test_backend, within_hang_guard, writes_to,
};
pub(crate) use forge_ui_base::test_support::{
    FORMAT_ISOLATES, error_toasts, in_test_app, install_presentation, quiet_bus,
    settle_paused_runtime_work, settle_runtime_work, settle_until,
};

use crate::locale_fragment;

const PRODUCER_CATALOGS: [MessageCatalog; 6] = [
    forge_types::COMMON_MESSAGES,
    forge_ui_base::REPO_MESSAGES,
    forge_transfer::TRANSFER_MESSAGES,
    forge_audio::AUDIO_MESSAGES,
    forge_integration_lifecycle::LIFECYCLE_MESSAGES,
    forge_server_console::SERVER_CONSOLE_MESSAGES,
];

fn own_catalogs(lang: Language) -> Vec<&'static str> {
    [
        locale_fragment(lang),
        forge_ui_base::locale_fragment(lang),
        forge_binding_capture::locale_fragment(lang),
        forge_server_console::locale_fragment(lang),
        forge_maintenance::locale_fragment(lang),
        forge_audio_screens::locale_fragment(lang),
        forge_overlay_designer::locale_fragment(lang),
    ]
    .into_iter()
    .chain(PRODUCER_CATALOGS.iter().map(|catalog| match lang {
        Language::En => catalog.en_ftl,
        Language::Uk => catalog.uk_ftl,
    }))
    .collect()
}

pub(crate) fn install_language(lang: Language) {
    forge_components::install_thread_language(
        forge_ui_base::catalog_language(lang),
        &own_catalogs(lang),
    );
}

pub(crate) fn shown_in_english<F>(failure: F) -> String
where
    F: Into<forge_ui_base::RepoFailure> + std::fmt::Display,
{
    forge_ui_base::test_support::shown_in_english(install_language, failure)
}
