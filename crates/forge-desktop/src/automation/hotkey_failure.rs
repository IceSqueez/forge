use forge_hotkey::HotkeyError;
use forge_hotkey::vocabulary::messages::failure;

use crate::shared::repo_failure::RepoFailure;

pub(crate) fn hotkey_failure(error: &HotkeyError) -> RepoFailure {
    RepoFailure::without_detail(failure(error), error)
}
