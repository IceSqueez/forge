use forge_engine::{EngineError, script_input_failure};
use forge_types::MessageRef;

use crate::script_rejection::{script_rejected, script_rejection};
use forge_ui_base::{ITEM_GONE, RepoFailure, VALUE_REJECTED};

pub fn engine_failure(error: EngineError) -> RepoFailure {
    let message = match &error {
        EngineError::Storage(storage) => return RepoFailure::from_storage_ref(storage),
        EngineError::Script(script) => {
            return script_rejection(script_input_failure(script), script);
        }
        EngineError::ScriptCompile(detail) => script_rejected(detail.as_str()),
        EngineError::ScheduleUnknownAction => return RepoFailure::action_gone(),
        EngineError::QueueNotFound(_) => MessageRef::new(ITEM_GONE),
        EngineError::DelayTooShort
        | EngineError::DueTooSoon
        | EngineError::DelayTooLong
        | EngineError::LateToleranceOutOfRange
        | EngineError::KeyTooLong
        | EngineError::ArgsTooLarge { .. }
        | EngineError::ArgsNotStorable(_)
        | EngineError::PendingCapReached
        | EngineError::ActionPendingCapReached
        | EngineError::SchedulerStopped => MessageRef::new(VALUE_REJECTED),
        EngineError::ConditionCanceled
        | EngineError::UndefinedVariables { .. }
        | EngineError::SchedulerChannelClosed
        | EngineError::QueueRefused(_)
        | EngineError::EngineChannelClosed
        | EngineError::EngineNoOutcome => return RepoFailure::operation(&error),
    };
    RepoFailure::shown(message, error)
}

#[cfg(test)]
mod tests {
    use forge_engine::EngineError;
    use forge_storage::{Language, StorageError};
    use forge_ui_base::RepoFailure;
    use rstest::rstest;

    use super::engine_failure;
    use crate::test_support::install_language;

    const OPERATION: &str = "The operation failed. Details are in the log.";
    const REJECTED: &str = "This value was not accepted. Check it and try again.";

    fn plain(failure: &RepoFailure) -> String {
        failure
            .text()
            .replace(forge_ui_base::test_support::FORMAT_ISOLATES, "")
    }

    #[rstest]
    #[case::engine_channel_closed(EngineError::EngineChannelClosed, OPERATION)]
    #[case::storage(
        EngineError::Storage(StorageError::Connection {
            reason: "database is locked".to_owned(),
        }),
        "forge could not read or write its data. Details are in the log."
    )]
    #[case::queue_not_found(
        EngineError::QueueNotFound(forge_types::QueueId::new()),
        "This item no longer exists. Reload the screen and try again."
    )]
    #[case::scheduler_channel_closed(EngineError::SchedulerChannelClosed, OPERATION)]
    #[case::delay_too_short(EngineError::DelayTooShort, REJECTED)]
    fn shows_fixed_message_keeping_cause_for_log(
        #[case] error: EngineError,
        #[case] expected: &str,
    ) {
        install_language(Language::En);
        let cause = error.to_string();

        let failure = engine_failure(error);

        assert_eq!(
            (plain(&failure), cause.contains(&failure.to_string())),
            (expected.to_owned(), true),
            "{cause}"
        );
    }

    #[test]
    fn schedule_for_vanished_action_reads_as_action_gone() {
        install_language(Language::En);

        let failure = engine_failure(EngineError::ScheduleUnknownAction);

        assert_eq!(failure, RepoFailure::action_gone());
    }

    #[test]
    fn script_compile_failure_reads_as_rejected_script_with_its_detail() {
        install_language(Language::En);
        let error = EngineError::ScriptCompile("missing brace".to_owned());
        let cause = error.to_string();

        let failure = engine_failure(error);

        let text = plain(&failure);
        assert_eq!(
            (
                text.starts_with("The script could not be used."),
                text.contains("missing brace"),
                failure.to_string()
            ),
            (true, true, cause)
        );
    }
}
