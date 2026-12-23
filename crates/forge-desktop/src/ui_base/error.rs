use forge_components::tr;
use forge_platform_core::PlatformError;
use forge_storage::StorageError;
use thiserror::Error;

use crate::shared::repo_failure::RepoFailure;

#[derive(Debug, Error)]
pub(crate) enum DesktopError {
    #[error("storage failed: {0}")]
    Storage(#[from] StorageError),
    #[error("file operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("data could not be encoded: {0}")]
    Encoding(#[from] serde_json::Error),
    #[error("the background task stopped")]
    TaskStopped,
    #[error("{0}")]
    Platform(#[from] PlatformError),
    #[error("the sign-in flow was already used")]
    SignInFlowConsumed,
    #[error("the sign-in was cancelled")]
    SignInCancelled,
}

impl DesktopError {
    pub(crate) fn user_message(&self) -> String {
        match self {
            Self::Storage(error) => RepoFailure::from_storage_ref(error).text(),
            Self::Io(_) => tr!("desktop_error_file"),
            Self::Encoding(_) => tr!("desktop_error_encoding"),
            Self::TaskStopped => tr!("desktop_error_task_stopped"),
            Self::Platform(error) => platform_message(error),
            Self::SignInFlowConsumed => tr!("desktop_error_sign_in_consumed"),
            Self::SignInCancelled => tr!("desktop_error_sign_in_cancelled"),
        }
    }
}

fn platform_message(error: &PlatformError) -> String {
    match error {
        PlatformError::Network { .. } => tr!("desktop_error_network"),
        PlatformError::Auth { .. }
        | PlatformError::ReauthRequired { .. }
        | PlatformError::DeviceAuthEnded(_) => tr!("desktop_error_auth_refused"),
        PlatformError::LoopbackPortInUse { port } => {
            tr!("desktop_error_loopback_port", port = i64::from(*port))
        }
        PlatformError::RateLimited { .. }
        | PlatformError::RateLimitExhausted
        | PlatformError::QuotaExhausted => tr!("desktop_error_rate_limited"),
        _ => tr!("desktop_error_platform"),
    }
}
