use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    DeviceAuthEnd, DeviceCodeAttempt, DeviceCodePrompt, DeviceCodeSignIn, PlatformError,
    SignInCancelled, credential_storage_error,
};
use forge_platform_twitch::{TWITCH_BROADCASTER_SCOPES, TwitchAuthFlow, TwitchSignIn};
use forge_storage::CredentialsRepo;
use forge_types::PlatformId;
use tokio_util::sync::CancellationToken;

pub(crate) struct TwitchDeviceCodeSignIn {
    sign_in: TwitchSignIn,
    credentials: Arc<dyn CredentialsRepo>,
}

impl TwitchDeviceCodeSignIn {
    pub(crate) fn new(sign_in: TwitchSignIn, credentials: Arc<dyn CredentialsRepo>) -> Self {
        Self {
            sign_in,
            credentials,
        }
    }
}

impl DeviceCodeSignIn for TwitchDeviceCodeSignIn {
    fn attempt(&self) -> Box<dyn DeviceCodeAttempt> {
        Box::new(TwitchDeviceCodeAttempt {
            flow: self.sign_in.broadcaster_flow(),
            credentials: Arc::clone(&self.credentials),
        })
    }
}

struct TwitchDeviceCodeAttempt {
    flow: TwitchAuthFlow,
    credentials: Arc<dyn CredentialsRepo>,
}

#[async_trait]
impl DeviceCodeAttempt for TwitchDeviceCodeAttempt {
    async fn start(&mut self) -> Result<DeviceCodePrompt, PlatformError> {
        let info = self.flow.start().await?;
        Ok(DeviceCodePrompt {
            user_code: info.user_code,
            verification_uri: info.verification_uri,
            expires_at: info.expires_at,
            poll_cadence: info.poll_cadence,
            requested_scopes: TWITCH_BROADCASTER_SCOPES,
        })
    }

    async fn complete(self: Box<Self>, cancelled: SignInCancelled) -> Result<(), PlatformError> {
        let Self {
            mut flow,
            credentials,
        } = *self;
        let polling = CancellationToken::new();
        let _stop_polling = polling.clone().drop_guard();
        let bundle = tokio::select! {
            biased;
            () = cancelled => {
                return Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled));
            }
            granted = flow.wait_for_authorization(polling.clone()) => granted?,
        };
        forge_platform_twitch::credentials::store(&*credentials, &bundle)
            .await
            .map_err(|error| {
                credential_storage_error(
                    PlatformId::Twitch.as_str(),
                    error.stored_secret_unrecoverable(),
                    error,
                )
            })?;
        tracing::info!(
            login = %bundle.user_info.login,
            id = %bundle.user_info.id,
            "twitch authorization complete",
        );
        Ok(())
    }
}
