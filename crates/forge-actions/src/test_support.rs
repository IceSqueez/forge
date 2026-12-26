mod screen;
mod stub_step;

pub(crate) use screen::{ActionsRepos, actions_deps, actions_screen};
pub(crate) use stub_step::StubStep;

pub(crate) use forge_host::test_support::{
    StubActions, StubHistory, every_registry_entry, pump_until, runtime, test_backend,
    test_backend_with_media,
};
pub(crate) use forge_integration_lifecycle::test_support::start_failure;
pub(crate) use forge_integration_presence::test_support::{
    FakeCollections, lifecycle_switch, owned_reward, switch_lifecycle,
};
pub(crate) use forge_registry::{
    Declares, StubTrigger, owned_sub_actions, owned_triggers, trigger_registry,
};
pub(crate) use forge_storage::test_support::MemoryScripts;
pub(crate) use forge_test_support::{action_running, toggled_step};
pub(crate) use forge_ui_base::test_support::{
    FORMAT_ISOLATES, blank_window, error_toasts, nav_log, press_undo, settle_runtime_work,
};

use forge_storage::Language;
use forge_types::{COMMON_MESSAGES, MessageCatalog};

use crate::locale_fragment;

const PRODUCER_CATALOGS: [MessageCatalog; 11] = [
    COMMON_MESSAGES,
    forge_ui_base::REPO_MESSAGES,
    forge_integration_lifecycle::LIFECYCLE_MESSAGES,
    forge_registry::CONDITION_MESSAGES,
    forge_registry::CONFIG_MESSAGES,
    forge_engine::ENGINE_MESSAGES,
    forge_run_kit::SCRIPT_MESSAGES,
    forge_soundboard::vocabulary::messages::SOUNDBOARD_MESSAGES,
    forge_speak_queue::vocabulary::messages::SPEAK_MESSAGES,
    forge_overlay::OVERLAY_MESSAGES,
    forge_overlay_delivery::OVERLAY_DELIVERY_MESSAGES,
];

fn own_catalogs(lang: Language) -> Vec<&'static str> {
    [
        locale_fragment(lang),
        forge_ui_base::locale_fragment(lang),
        forge_integration_presence::locale_fragment(lang),
        forge_form_kit::locale_fragment(lang),
        forge_run_kit::locale_fragment(lang),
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
    forge_ui_base::install_integration_declarations(forge_host::integration_catalog::declarations());
    forge_components::install_thread_language(
        forge_ui_base::catalog_language(lang),
        &own_catalogs(lang),
    );
}
