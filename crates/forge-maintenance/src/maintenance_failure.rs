use forge_transfer::TransferError;
use forge_update::UpdateError;

use crate::restore_problem::RestoreProblem;
use forge_diagnostics::LogArchiveError;
use forge_ui_base::RepoFailure;

pub fn transfer_failure(error: TransferError) -> RepoFailure {
    let failure = RepoFailure::shown(error.user_message(), &error);
    match RestoreProblem::classified(&error) {
        Some(problem) => failure.worded(problem),
        None => failure,
    }
}

pub fn update_failure(error: UpdateError) -> RepoFailure {
    RepoFailure::operation(error)
}

pub fn log_archive_failure(error: LogArchiveError) -> RepoFailure {
    match error {
        LogArchiveError::File(error) => RepoFailure::from(error),
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::Language;
    use forge_transfer::TransferError;
    use forge_ui_base::RepoFailure;
    use forge_update::UpdateError;
    use rstest::rstest;

    use super::{transfer_failure, update_failure};
    use crate::test_support::{FORMAT_ISOLATES, install_language};

    #[rstest]
    #[case::update_rate_limited(
        || update_failure(UpdateError::RateLimited),
        UpdateError::RateLimited.to_string(),
        "The operation failed. Details are in the log."
    )]
    #[case::transfer_not_a_bundle(
        || transfer_failure(TransferError::NotABundle),
        TransferError::NotABundle.to_string(),
        "This file is not a forge backup."
    )]
    fn shows_fixed_message_keeping_cause_for_log(
        #[case] present: fn() -> RepoFailure,
        #[case] cause: String,
        #[case] expected: &str,
    ) {
        install_language(Language::En);

        let failure = present();

        assert_eq!(
            (
                failure.text().replace(FORMAT_ISOLATES, ""),
                cause.contains(&failure.to_string())
            ),
            (expected.to_owned(), true),
            "{cause}"
        );
    }
}
