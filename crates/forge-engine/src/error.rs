use forge_registry::SECONDS_PER_DAY;
use forge_script::ScriptError;
use forge_storage::{RunRefusal, StorageError};
use forge_types::QueueId;
use thiserror::Error;

use crate::schedule_limits::{
    MAX_LATE_TOLERANCE, MAX_PENDING_SCHEDULED_RUNS, MAX_PENDING_SCHEDULED_RUNS_PER_ACTION,
    MAX_SCHEDULE_DELAY, MAX_SCHEDULE_KEY_CHARS, MAX_SCHEDULED_ARGS_BYTES, MIN_LATE_TOLERANCE,
    MIN_SCHEDULE_DELAY,
};

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Storage(#[from] StorageError),

    #[error(transparent)]
    Script(#[from] ScriptError),

    #[error("compile: {0}")]
    ScriptCompile(String),

    #[error("condition evaluation did not run to completion")]
    ConditionCanceled,

    #[error("condition references undefined variables: {}", .names.join(", "))]
    UndefinedVariables { names: Vec<String> },

    #[error("scheduler channel closed")]
    SchedulerChannelClosed,

    #[error("queue not found: {0}")]
    QueueNotFound(QueueId),

    #[error("queue refused the run: {0}")]
    QueueRefused(RunRefusal),

    #[error("engine channel closed")]
    EngineChannelClosed,

    #[error("engine stopped before the step reported an outcome")]
    EngineNoOutcome,

    #[error("the target action does not exist")]
    ScheduleUnknownAction,

    #[error("the delay must be at least {} s", MIN_SCHEDULE_DELAY.as_secs())]
    DelayTooShort,

    #[error("the date-time must be at least {} s from now", MIN_SCHEDULE_DELAY.as_secs())]
    DueTooSoon,

    #[error("the delay must be at most {} days", MAX_SCHEDULE_DELAY.as_secs() / SECONDS_PER_DAY)]
    DelayTooLong,

    #[error("the late tolerance must be between {} s and {} days", MIN_LATE_TOLERANCE.as_secs(), MAX_LATE_TOLERANCE.as_secs() / SECONDS_PER_DAY)]
    LateToleranceOutOfRange,

    #[error("the key is longer than {MAX_SCHEDULE_KEY_CHARS} characters")]
    KeyTooLong,

    #[error("the captured variables take {bytes} bytes, more than {MAX_SCHEDULED_ARGS_BYTES}")]
    ArgsTooLarge { bytes: usize },

    #[error("the captured variables cannot be stored: {0}")]
    ArgsNotStorable(#[from] serde_json::Error),

    #[error("{MAX_PENDING_SCHEDULED_RUNS} scheduled runs are already pending")]
    PendingCapReached,

    #[error(
        "{MAX_PENDING_SCHEDULED_RUNS_PER_ACTION} scheduled runs of this action are already pending"
    )]
    ActionPendingCapReached,

    #[error("the scheduler has stopped")]
    SchedulerStopped,
}
