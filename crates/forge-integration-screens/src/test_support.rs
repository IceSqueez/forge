use forge_discord::DiscordError;
use forge_ui_base::RepoFailure;

pub fn discord_failure(error: DiscordError) -> RepoFailure {
    crate::discord_failure::discord_failure(error)
}

#[cfg(test)]
pub(crate) use fixtures::*;
#[cfg(test)]
pub(crate) use laid_out_text::*;
#[cfg(test)]
pub(crate) use scripted_setup::ScriptedSetup;

#[cfg(test)]
mod laid_out_text;
#[cfg(test)]
mod scripted_setup;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;
    use forge_types::{COMMON_MESSAGES, MessageCatalog};

    pub(crate) use forge_bus::NullEventLogRepo;
    pub(crate) use forge_host::test_support::{
        SettingWrite, StubActions, StubHistory, alive_tasks, default_twitch_bot, idle_supervisor,
        paused_runtime, pump, pump_until, runtime, sandboxed_provider, stub_action_engine,
        test_backend, test_backend_with_actions_and_triggers, wait_until_worker_drains_to,
        worker_runtime,
    };
    pub(crate) use forge_integration_lifecycle::test_support::start_failure;
    pub(crate) use forge_integration_presence::test_support::{
        FakeCollections, hub_crumb_targets, owned_reward,
    };
    pub(crate) use forge_registry::{owned_sub_actions, owned_triggers};
    pub(crate) use forge_storage::test_support::{link, seed_action, seed_trigger, trigger_of};
    pub(crate) use forge_test_support::{action_running, toggled_step};
    pub(crate) use forge_ui_base::test_support::{
        ClickArea, FORMAT_ISOLATES, click_grid, click_selector, error_toasts, install_presentation,
        nav_log, open_under_root, quiet_bus, settle_paused_runtime_work, settle_runtime_work,
        settle_until, settle_until_tasks_drain_to,
    };

    use crate::locale_fragment;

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
            forge_integration_presence::locale_fragment(lang),
            forge_form_kit::locale_fragment(lang),
            forge_run_kit::locale_fragment(lang),
        ]
        .into_iter()
        .chain(
            PRODUCER_CATALOGS
                .iter()
                .chain(forge_host::INTEGRATION_MESSAGE_CATALOGS)
                .map(|catalog| match lang {
                    Language::En => catalog.en_ftl,
                    Language::Uk => catalog.uk_ftl,
                }),
        )
        .collect()
    }

    pub(crate) fn install_language(lang: Language) {
        forge_ui_base::install_integration_declarations(forge_host::declarations());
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
