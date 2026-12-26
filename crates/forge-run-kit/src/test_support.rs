use forge_components::SearchState;
use forge_storage::Language;
use forge_types::{ActionId, COMMON_MESSAGES, IntegrationId, MessageCatalog};
use forge_ui_base::Loadable;
use gpui::Context;

use crate::{ActionChoice, ActionPicker, RunHistoryModal, SCRIPT_MESSAGES, locale_fragment};

pub use crate::test_run::{WatchedRig, press_run_again, toasts};

const PRODUCER_CATALOGS: [MessageCatalog; 4] = [
    forge_ui_base::REPO_MESSAGES,
    COMMON_MESSAGES,
    forge_engine::ENGINE_MESSAGES,
    SCRIPT_MESSAGES,
];

pub(crate) fn install_language(lang: Language) {
    let catalogs: Vec<&'static str> = [locale_fragment(lang), forge_ui_base::locale_fragment(lang)]
        .into_iter()
        .chain(PRODUCER_CATALOGS.iter().map(|catalog| match lang {
            Language::En => catalog.en_ftl,
            Language::Uk => catalog.uk_ftl,
        }))
        .collect();
    forge_components::install_thread_language(forge_ui_base::catalog_language(lang), &catalogs);
}

pub fn picker_actions(picker: &ActionPicker) -> &Loadable<Vec<ActionChoice>> {
    &picker.actions
}

pub fn picker_filter(picker: &ActionPicker) -> &SearchState {
    &picker.filter
}

pub fn matched_action_ids(picker: &ActionPicker) -> Vec<ActionId> {
    picker.matched_action_ids()
}

pub fn select_action(picker: &mut ActionPicker, id: ActionId, cx: &mut Context<ActionPicker>) {
    picker.select_action(id, cx);
}

pub fn open_integration(
    modal: &mut RunHistoryModal,
    integration: IntegrationId,
    cx: &mut Context<RunHistoryModal>,
) {
    modal.open_integration(integration, cx);
}
