use forge_server::{ServerError, ServerHandle};

use crate::server_failure::server_failure;
use forge_ui_base::RepoFailure;

pub async fn restart_ignoring_disabled(handle: &ServerHandle) -> Result<(), RepoFailure> {
    match handle.restart().await {
        Ok(()) => Ok(()),
        Err(ServerError::Disabled) => Ok(()),
        Err(other) => Err(server_failure(other)),
    }
}
