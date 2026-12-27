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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_server::ServerSettings;
    use forge_storage::{Language, SettingsRepo};
    use tokio::net::TcpListener;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{TestBackend, stopped_server_handle, test_backend};

    const LOOPBACK: &str = "127.0.0.1";

    async fn persist_bind(backend: &Arc<TestBackend>, port: u16) {
        let repo_handle = backend.settings_repo();
        let repo = repo_handle.as_ref();
        ServerSettings::save_bind_address(repo, LOOPBACK)
            .await
            .expect("save bind address");
        ServerSettings::save_port(repo, port)
            .await
            .expect("save port");
    }

    async fn restart_on_held_port() -> (String, u16) {
        install_language(Language::En);
        let (backend, _writes) = test_backend();
        let squatter = TcpListener::bind(format!("{LOOPBACK}:0"))
            .await
            .expect("squatter bind");
        let port = squatter.local_addr().expect("squatter addr").port();
        persist_bind(&backend, port).await;
        let handle = stopped_server_handle(&backend).await;

        let failure = restart_ignoring_disabled(&handle)
            .await
            .expect_err("a port already held must surface");
        drop(squatter);
        (failure.text(), port)
    }

    #[tokio::test]
    async fn swallows_restart_refused_by_settings_switch() {
        let (backend, _writes) = test_backend();
        ServerSettings::save_enabled(backend.settings_repo().as_ref() as &dyn SettingsRepo, false)
            .await
            .expect("save enabled");
        let handle = stopped_server_handle(&backend).await;

        assert_eq!(restart_ignoring_disabled(&handle).await, Ok(()));
    }

    #[tokio::test]
    async fn bind_failure_names_refused_address() {
        let (shown, port) = restart_on_held_port().await;

        assert!(shown.contains(&format!("{LOOPBACK}:{port}")), "{shown}");
    }

    #[tokio::test]
    async fn bind_failure_hides_os_error_text() {
        let (shown, _port) = restart_on_held_port().await;

        assert!(!shown.contains("os error"), "{shown}");
    }
}
