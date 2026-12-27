use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    DeviceAuthEnd, DeviceCodeAttempt, DeviceCodeEndTexts, DeviceCodePrompt, DeviceCodeSignIn,
    PlatformError, SignInCancelled, credential_storage_error,
};
use tokio_util::sync::CancellationToken;

use super::TwitchBotAccount;
use crate::auth::{TWITCH_BOT_SCOPES, TwitchAuthFlow};
use crate::error::TwitchError;
use crate::vocabulary::{PLATFORM_ID, messages};

pub(super) struct BotDeviceCodeSignIn {
    bot: Arc<TwitchBotAccount>,
}

impl BotDeviceCodeSignIn {
    pub(super) fn new(bot: Arc<TwitchBotAccount>) -> Self {
        Self { bot }
    }
}

impl DeviceCodeSignIn for BotDeviceCodeSignIn {
    fn attempt(&self) -> Box<dyn DeviceCodeAttempt> {
        Box::new(BotDeviceCodeAttempt {
            flow: self.bot.new_flow(),
            bot: Arc::clone(&self.bot),
        })
    }

    fn end_texts(&self) -> DeviceCodeEndTexts {
        DeviceCodeEndTexts {
            denied: messages::bot_sign_in_denied(),
            unsafe_link: messages::sign_in_link_unsafe(),
        }
    }
}

struct BotDeviceCodeAttempt {
    flow: TwitchAuthFlow,
    bot: Arc<TwitchBotAccount>,
}

#[async_trait]
impl DeviceCodeAttempt for BotDeviceCodeAttempt {
    async fn start(&mut self) -> Result<DeviceCodePrompt, PlatformError> {
        tracing::info!("starting twitch bot device flow");
        let info = self.flow.start().await?;
        Ok(DeviceCodePrompt {
            user_code: info.user_code,
            verification_uri: info.verification_uri,
            expires_at: info.expires_at,
            poll_cadence: info.poll_cadence,
            requested_scopes: TWITCH_BOT_SCOPES,
        })
    }

    async fn complete(self: Box<Self>, cancelled: SignInCancelled) -> Result<(), PlatformError> {
        let Self { mut flow, bot } = *self;
        let polling = CancellationToken::new();
        let _stop_polling = polling.clone().drop_guard();
        let bundle = tokio::select! {
            biased;
            () = cancelled => {
                return Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled));
            }
            granted = flow.wait_for_authorization(polling.clone()) => granted?,
        };
        let status = bot.adopt_grant(bundle).await.map_err(grant_failure)?;
        tracing::info!(login = ?status.login(), "twitch bot authorization complete");
        Ok(())
    }
}

fn grant_failure(error: TwitchError) -> PlatformError {
    match error {
        TwitchError::SameAsBroadcaster => PlatformError::DeviceAuthEnded(DeviceAuthEnd::Refused),
        TwitchError::CredentialStorage(e) => {
            credential_storage_error(PLATFORM_ID, e.stored_secret_unrecoverable(), e)
        }
        other => other.into_platform_error(),
    }
}
