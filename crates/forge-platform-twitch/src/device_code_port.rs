use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    DeviceAuthEnd, DeviceCodeAttempt, DeviceCodeEndTexts, DeviceCodePrompt, DeviceCodeSignIn,
    PlatformError, SignInCancelled, credential_storage_error,
};
use forge_storage::CredentialsRepo;
use tokio_util::sync::CancellationToken;

use crate::auth::{TWITCH_BROADCASTER_SCOPES, TWITCH_CLIENT_ID_ENV, TwitchAuthFlow, TwitchSignIn};
use crate::credentials;
use crate::vocabulary::PLATFORM_ID;
use crate::vocabulary::messages;

const CLIENT_ID_LOG_PREFIX_CHARS: usize = 6;

pub(crate) struct BroadcasterDeviceCodeSignIn {
    sign_in: TwitchSignIn,
    creds: Arc<dyn CredentialsRepo>,
}

impl BroadcasterDeviceCodeSignIn {
    pub(crate) fn new(sign_in: TwitchSignIn, creds: Arc<dyn CredentialsRepo>) -> Self {
        Self { sign_in, creds }
    }
}

impl DeviceCodeSignIn for BroadcasterDeviceCodeSignIn {
    fn attempt(&self) -> Box<dyn DeviceCodeAttempt> {
        Box::new(BroadcasterDeviceCodeAttempt {
            flow: self.sign_in.broadcaster_flow(),
            creds: Arc::clone(&self.creds),
        })
    }

    fn end_texts(&self) -> DeviceCodeEndTexts {
        DeviceCodeEndTexts {
            denied: messages::sign_in_denied(),
            unsafe_link: messages::sign_in_link_unsafe(),
        }
    }
}

struct BroadcasterDeviceCodeAttempt {
    flow: TwitchAuthFlow,
    creds: Arc<dyn CredentialsRepo>,
}

#[async_trait]
impl DeviceCodeAttempt for BroadcasterDeviceCodeAttempt {
    async fn start(&mut self) -> Result<DeviceCodePrompt, PlatformError> {
        log_sign_in_start(self.flow.client_id());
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
        let Self { mut flow, creds } = *self;
        let polling = CancellationToken::new();
        let _stop_polling = polling.clone().drop_guard();
        let bundle = tokio::select! {
            biased;
            () = cancelled => {
                return Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled));
            }
            granted = flow.wait_for_authorization(polling.clone()) => granted?,
        };
        credentials::store(creds.as_ref(), &bundle)
            .await
            .map_err(|e| {
                credential_storage_error(PLATFORM_ID, e.stored_secret_unrecoverable(), e)
            })?;
        tracing::info!(
            login = %bundle.user_info.login,
            id = %bundle.user_info.id,
            "twitch authorization complete",
        );
        Ok(())
    }
}

fn log_sign_in_start(client_id: &str) {
    let source = if std::env::var(TWITCH_CLIENT_ID_ENV).is_ok_and(|value| !value.is_empty()) {
        "runtime env"
    } else {
        "compiled default"
    };
    tracing::info!(
        source,
        id_prefix = %client_id.chars().take(CLIENT_ID_LOG_PREFIX_CHARS).collect::<String>(),
        "starting twitch device flow",
    );
}
