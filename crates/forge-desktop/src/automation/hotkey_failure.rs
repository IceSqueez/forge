use forge_hotkey::HotkeyError;
use forge_hotkey::vocabulary::messages::failure;

use forge_ui_base::RepoFailure;

pub(crate) fn hotkey_failure(error: &HotkeyError) -> RepoFailure {
    RepoFailure::without_detail(failure(error), error)
}
