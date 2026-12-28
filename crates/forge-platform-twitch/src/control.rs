use async_trait::async_trait;
use forge_platform_core::{
    BuiltinControl, ChatPlatform, ControlFailure, ControlOutcome, CredentialState, PlatformError,
};
use forge_storage::StorageError;
use tracing::warn;

use crate::builtin::TwitchIntegrationBundle;
use crate::credentials::load;

#[async_trait]
impl BuiltinControl for TwitchIntegrationBundle {
    async fn reconnect(&self) -> ControlOutcome {
        load(self.credentials().as_ref())
            .await
            .map_err(credential_load_failure)?
            .ok_or(ControlFailure::NotConnected)?;

        self.platform().connect().await.map_err(|e| match e {
            PlatformError::ReauthRequired { .. } => ControlFailure::NotConnected,
            other => {
                warn!(error = %other, "twitch reconnect failed");
                ControlFailure::Transport
            }
        })
    }

    async fn disconnect(&self) -> ControlOutcome {
        self.platform().disconnect().await.map_err(|e| {
            warn!(error = %e, "twitch disconnect failed");
            ControlFailure::Transport
        })
    }

    async fn refresh_token(&self) -> ControlOutcome {
        let outcome = self.refresh_stored_token().await;
        if matches!(outcome, Err(ControlFailure::Unauthorized)) {
            self.credentials_manager()
                .credential_state()
                .report(CredentialState::ReauthRequired);
        }
        outcome
    }
}

impl TwitchIntegrationBundle {
    async fn refresh_stored_token(&self) -> ControlOutcome {
        let stored = load(self.credentials().as_ref())
            .await
            .map_err(credential_load_failure)?
            .ok_or(ControlFailure::NotConnected)?;

        if stored.refresh_token.is_none() {
            return Err(ControlFailure::Unauthorized);
        }

        match self
            .credentials_manager()
            .refresh(&stored.access_token)
            .await
        {
            Ok(_) => {
                self.refresh_identity().await;
                Ok(())
            }
            Err(PlatformError::ReauthRequired { .. }) => Err(ControlFailure::Unauthorized),
            Err(e) => {
                warn!(error = %e, "twitch token refresh failed");
                Err(ControlFailure::Transport)
            }
        }
    }
}

fn credential_load_failure(e: StorageError) -> ControlFailure {
    warn!(error = %e, "twitch credentials could not be loaded");
    if e.stored_secret_unrecoverable() {
        ControlFailure::Unauthorized
    } else {
        ControlFailure::Transport
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_platform_core::{BuiltinControl, ControlFailure};
    use forge_storage::StorageError;

    use crate::builtin::TwitchIntegrationBundle;
    use crate::test_support::bot_account::KeyedRepo;

    fn undecryptable() -> StorageError {
        StorageError::Decryption
    }

    fn offline() -> StorageError {
        StorageError::Connection {
            reason: "offline".to_owned(),
        }
    }

    async fn bundle_over(
        repo: Arc<KeyedRepo>,
    ) -> (
        crate::test_support::ScriptedHelix,
        Arc<TwitchIntegrationBundle>,
    ) {
        crate::test_support::live_bundle(crate::test_support::LiveSetup {
            creds: repo,
            ..crate::test_support::LiveSetup::default()
        })
        .await
    }

    #[derive(Clone, Copy)]
    enum Verb {
        Reconnect,
        RefreshToken,
    }

    async fn run(bundle: &TwitchIntegrationBundle, verb: Verb) -> Result<(), ControlFailure> {
        match verb {
            Verb::Reconnect => bundle.reconnect().await,
            Verb::RefreshToken => bundle.refresh_token().await,
        }
    }

    mod credential_load_failure {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::undecryptable_reconnect(
            undecryptable,
            Verb::Reconnect,
            ControlFailure::Unauthorized
        )]
        #[case::undecryptable_refresh_token(
            undecryptable,
            Verb::RefreshToken,
            ControlFailure::Unauthorized
        )]
        #[case::offline_reconnect(offline, Verb::Reconnect, ControlFailure::Transport)]
        #[case::offline_refresh_token(offline, Verb::RefreshToken, ControlFailure::Transport)]
        #[tokio::test]
        async fn asks_for_sign_in_only_when_secret_is_lost(
            #[case] error: fn() -> StorageError,
            #[case] verb: Verb,
            #[case] want: ControlFailure,
        ) {
            let repo = Arc::new(KeyedRepo::default());
            repo.fail_loads_with(error);
            let (_helix, bundle) = bundle_over(repo).await;

            assert_eq!(run(&bundle, verb).await, Err(want));
        }
    }

    mod missing_credential {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::reconnect(Verb::Reconnect)]
        #[case::refresh_token(Verb::RefreshToken)]
        #[tokio::test]
        async fn reports_not_connected(#[case] verb: Verb) {
            let (_helix, bundle) = bundle_over(Arc::new(KeyedRepo::default())).await;

            assert_eq!(run(&bundle, verb).await, Err(ControlFailure::NotConnected));
        }
    }
}
