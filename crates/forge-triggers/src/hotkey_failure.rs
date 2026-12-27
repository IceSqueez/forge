use forge_hotkey::HotkeyError;
use forge_hotkey::vocabulary::messages::failure;

use forge_ui_base::RepoFailure;

pub(crate) fn hotkey_failure(error: &HotkeyError) -> RepoFailure {
    RepoFailure::without_detail(failure(error), error)
}

#[cfg(test)]
mod tests {
    use forge_hotkey::HotkeyError;
    use forge_storage::Language;

    use super::hotkey_failure;
    use crate::test_support::install_language;

    fn backend_error() -> HotkeyError {
        HotkeyError::Backend("portal socket refused".to_owned())
    }

    #[test]
    fn hides_backend_detail_from_text() {
        install_language(Language::En);

        let failure = hotkey_failure(&backend_error());

        assert!(
            !failure.text().contains("portal socket refused"),
            "{}",
            failure.text()
        );
    }

    #[test]
    fn keeps_cause_for_log() {
        install_language(Language::En);
        let error = backend_error();

        let failure = hotkey_failure(&error);

        assert_eq!(failure.to_string(), error.to_string());
    }
}
