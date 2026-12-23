use forge_transfer::TransferError;
use forge_update::UpdateError;

use crate::data_flows::restore_problem::RestoreProblem;
use crate::diagnostics::log_archive::LogArchiveError;
use crate::shared::repo_failure::RepoFailure;

pub(crate) fn transfer_failure(error: TransferError) -> RepoFailure {
    let failure = RepoFailure::shown(error.user_message(), &error);
    match RestoreProblem::classified(&error) {
        Some(problem) => failure.worded(problem),
        None => failure,
    }
}

pub(crate) fn update_failure(error: UpdateError) -> RepoFailure {
    RepoFailure::operation(error)
}

pub(crate) fn log_archive_failure(error: LogArchiveError) -> RepoFailure {
    match error {
        LogArchiveError::File(error) => RepoFailure::from(error),
    }
}
