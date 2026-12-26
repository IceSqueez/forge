use forge_engine::QueueDepth;
use forge_script::ScriptError;
use forge_steps::StepsError;
use forge_types::QueueId;
use forge_ui_base::RepoFailure;

use crate::QueueHealth;

pub fn queue_depth(health: &QueueHealth, id: QueueId) -> Option<QueueDepth> {
    health.depth(id)
}

pub fn script_failure(error: &ScriptError) -> RepoFailure {
    crate::script_failure::script_failure(error)
}

pub fn script_catalog_failure(error: StepsError) -> RepoFailure {
    crate::script_failure::script_catalog_failure(error)
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;
    use forge_types::{COMMON_MESSAGES, MessageCatalog};

    pub(crate) use forge_bus::NullEventLogRepo;
    pub(crate) use forge_host::test_support::{
        StubActions, alive_tasks, held_queue_scheduler, pump, pump_until, runtime,
        sandboxed_provider, test_backend_with_scripts, test_backend_with_scripts_and_actions,
        worker_runtime,
    };
    pub(crate) use forge_storage::test_support::MemoryScripts;
    pub(crate) use forge_test_support::{action_running, toggled_step};
    pub(crate) use forge_ui_base::test_support::{
        FORMAT_ISOLATES, error_toasts, install_presentation, press_undo, settle_runtime_work,
        settle_until, settle_until_tasks_drain_to,
    };

    use crate::locale_fragment;

    const PRODUCER_CATALOGS: [MessageCatalog; 4] = [
        COMMON_MESSAGES,
        forge_ui_base::REPO_MESSAGES,
        forge_engine::ENGINE_MESSAGES,
        forge_run_kit::SCRIPT_MESSAGES,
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

    pub(crate) fn message_in(lang: Language, key: &str) -> String {
        forge_components::resolve_in_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
            key,
        )
    }

    pub(crate) fn shown_in_english<F>(failure: F) -> String
    where
        F: Into<forge_ui_base::RepoFailure> + std::fmt::Display,
    {
        forge_ui_base::test_support::shown_in_english(install_language, failure)
    }
}
