use forge_hotkey::HotkeyError;
use forge_ui_base::RepoFailure;

pub fn hotkey_failure(error: &HotkeyError) -> RepoFailure {
    crate::hotkey_failure::hotkey_failure(error)
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;
    use forge_types::{COMMON_MESSAGES, MessageCatalog};

    pub(crate) use forge_binding_capture::test_support::stored_shortcut_overrides;
    pub(crate) use forge_host::test_support::{
        ReadFault, SETTINGS_READ_FAILED, SETTINGS_WRITE_FAILED, SettingWrite, StubActions,
        TestBackend, every_registry_entry, pump, pump_until, runtime, sandboxed_provider,
        test_backend, writes_to,
    };
    pub(crate) use forge_integration_presence::test_support::{
        FakeCollections, hub_crumb_targets, lifecycle_switch, owned_reward, switch_lifecycle,
    };
    pub(crate) use forge_registry::{Declares, StubTrigger, owned_triggers, trigger_registry};
    pub(crate) use forge_storage::test_support::trigger_of;
    pub(crate) use forge_test_support::action_running;
    pub(crate) use forge_ui_base::test_support::{
        click_outside_the_list, click_selector, error_toasts, install_presentation,
        open_under_root, press_undo, quiet_bus, settle_focus, settle_runtime_work,
    };

    use crate::locale_fragment;

    const PRODUCER_CATALOGS: [MessageCatalog; 7] = [
        COMMON_MESSAGES,
        forge_ui_base::REPO_MESSAGES,
        forge_integration_lifecycle::LIFECYCLE_MESSAGES,
        forge_registry::CONDITION_MESSAGES,
        forge_registry::CONFIG_MESSAGES,
        forge_hotkey::vocabulary::messages::HOTKEY_MESSAGES,
        forge_midi::vocabulary::messages::MIDI_MESSAGES,
    ];

    fn own_catalogs(lang: Language) -> Vec<&'static str> {
        [
            locale_fragment(lang),
            forge_ui_base::locale_fragment(lang),
            forge_binding_capture::locale_fragment(lang),
            forge_integration_presence::locale_fragment(lang),
            forge_form_kit::locale_fragment(lang),
            forge_run_kit::locale_fragment(lang),
        ]
        .into_iter()
        .chain(PRODUCER_CATALOGS.iter().map(|catalog| match lang {
            Language::En => catalog.en_ftl,
            Language::Uk => catalog.uk_ftl,
        }))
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

    pub(crate) fn shown_in_english<F>(failure: F) -> String
    where
        F: Into<forge_ui_base::RepoFailure> + std::fmt::Display,
    {
        forge_ui_base::test_support::shown_in_english(install_language, failure)
    }
}
