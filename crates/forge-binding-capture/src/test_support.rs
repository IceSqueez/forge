use forge_storage::StorageError;

use crate::shortcut_overrides::{KEYBOARD_SHORTCUTS, ShortcutOverrides, load_overrides};

pub fn stored_shortcut_overrides(raw: Option<&str>) -> Result<ShortcutOverrides, StorageError> {
    let (backend, _writes) = forge_host::test_support::test_backend();
    if let Some(raw) = raw {
        backend.seed_raw(&KEYBOARD_SHORTCUTS, raw);
    }
    forge_host::test_support::runtime().block_on(load_overrides(backend.settings_repo()))
}

#[cfg(test)]
pub(crate) fn install_language(lang: forge_storage::Language) {
    forge_components::install_thread_language(
        forge_ui_base::catalog_language(lang),
        &[crate::locale_fragment(lang)],
    );
}
