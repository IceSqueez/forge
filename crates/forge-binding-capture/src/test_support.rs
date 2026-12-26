use forge_storage::{Language, StorageError};

use crate::locale_fragment;
use crate::shortcut_overrides::{KEYBOARD_SHORTCUTS, ShortcutOverrides, load_overrides};

pub(crate) fn install_language(lang: Language) {
    forge_components::install_thread_language(
        forge_ui_base::catalog_language(lang),
        &[locale_fragment(lang)],
    );
}

pub(crate) fn stored_shortcut_overrides(
    raw: Option<&str>,
) -> Result<ShortcutOverrides, StorageError> {
    let (backend, _writes) = forge_host::test_support::test_backend();
    if let Some(raw) = raw {
        backend.seed_raw(&KEYBOARD_SHORTCUTS, raw);
    }
    forge_host::test_support::runtime().block_on(load_overrides(backend.settings_repo()))
}
