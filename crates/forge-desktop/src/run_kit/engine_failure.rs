use forge_runtime::{EngineError, script_input_failure};
use forge_types::MessageRef;

use crate::run_kit::script_rejection::script_rejection;
use crate::shared::repo_failure::{ITEM_GONE, RepoFailure, VALUE_REJECTED};

pub(crate) fn engine_failure(error: EngineError) -> RepoFailure {
    let message = match &error {
        EngineError::Storage(storage) => return RepoFailure::from_storage_ref(storage),
        EngineError::Script(script) => {
            return script_rejection(script_input_failure(script), script);
        }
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
