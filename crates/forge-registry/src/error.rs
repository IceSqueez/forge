use crate::config_messages::step_rejected;
use crate::config_problem::{ConfigProblem, ConfigReason};

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("duplicate kind id: {0}")]
    DuplicateId(String),

    #[error(
        "trigger kinds {kind_id} and {conflicting_with} declare different roles for the same events"
    )]
    ConflictingEventRole {
        kind_id: String,
        conflicting_with: String,
    },

    #[error("unknown kind id: {0}")]
    UnknownKindId(String),

    #[error("{0}")]
    InvalidConfig(ConfigProblem),

    #[error("sub-action nesting depth {0} exceeds the configured bound")]
    DepthExceeded(u32),

    #[error("remapped {namespace} reference is not a valid id: {value}")]
    InvalidRemap { namespace: String, value: String },

    #[error("runner initialization failed: {0}")]
    RunnerInit(String),

    #[error("os service unavailable: {0}")]
    OsServiceUnavailable(String),

    #[error("os operation failed: {0}")]
    OsOperationFailed(String),
}

impl RegistryError {
    pub(crate) fn invalid_field(field: impl Into<String>, reason: ConfigReason) -> Self {
        Self::InvalidConfig(ConfigProblem::field(field, reason))
    }

    pub fn into_config_problem(self) -> ConfigProblem {
        match self {
            Self::InvalidConfig(problem) => problem,
            _ => ConfigProblem::whole(step_rejected()),
        }
    }
}
