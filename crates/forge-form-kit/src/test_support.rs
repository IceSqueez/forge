use forge_components::TextInput;
use gpui::Entity;

use crate::{AmountScale, ConfigField, TriggerFillForm};

pub fn unit_picker_key(scale: &AmountScale, key: &str) -> String {
    scale.unit_picker_key(key)
}

pub fn fill_name_field(form: &TriggerFillForm) -> Entity<TextInput> {
    form.name_field.clone()
}

pub fn fill_fields(form: &TriggerFillForm) -> &[ConfigField] {
    &form.fields
}

pub fn fill_saving(form: &TriggerFillForm) -> bool {
    form.saving
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;

    pub(crate) use forge_host::test_support::{
        ReadFault, SettingWrite, TestBackend, every_registry_entry, runtime, test_backend,
        writes_to,
    };
    pub(crate) use forge_integration_presence::test_support::{
        FakeCollections, foreign_reward, owned_reward,
    };
    pub(crate) use forge_registry::{Declares, StubTrigger, trigger_registry};
    pub(crate) use forge_ui_base::test_support::{
        FORMAT_ISOLATES, error_toasts, install_presentation, settle_runtime_work,
    };

    use crate::locale_fragment;

    const PRODUCER_CATALOGS: [forge_types::MessageCatalog; 3] = [
        forge_registry::CONDITION_MESSAGES,
        forge_registry::CONFIG_MESSAGES,
        forge_engine::ENGINE_MESSAGES,
    ];

    fn own_catalogs(lang: Language) -> Vec<&'static str> {
        [locale_fragment(lang), forge_ui_base::locale_fragment(lang)]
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

    pub(crate) fn message_in(lang: Language, key: &str) -> String {
        forge_components::resolve_in_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
            key,
        )
    }
}
