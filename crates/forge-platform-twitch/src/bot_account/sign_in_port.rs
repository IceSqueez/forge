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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::Notify;
    use wiremock::matchers::path;
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    use super::*;
    use crate::auth::{DeviceTiming, TwitchAccountRole, TwitchAuthFlowConfig};
    use crate::credentials::TWITCH_BOT_CREDENTIAL_ID;
    use crate::test_support::SELF_USER_ID;
    use crate::test_support::bot_account::{BotHarness, CLIENT_ID};
    use crate::test_support::{helix_gateway_at, oauth_client_at};

    const QUICK_POLL: Duration = Duration::from_millis(5);
    const HANG_GUARD: Duration = Duration::from_secs(30);

    fn ok(body: serde_json::Value) -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body)
    }

    async fn device_harness() -> BotHarness {
        let harness = BotHarness::without_bot_row().await;
        harness
            .mount(
                "POST",
                "/device",
                ok(serde_json::json!({
                    "device_code": "BOT_DEVICE",
                    "user_code": "ABCD-EFGH",
                    "verification_uri": "https://www.twitch.tv/activate",
                    "expires_in": 1800,
                    "interval": 5,
                })),
            )
            .await;
        harness
    }

    async fn granting_streamer_account() -> BotHarness {
        let harness = device_harness().await;
        harness
            .mount(
                "POST",
                "/token",
                ok(serde_json::json!({
                    "access_token": "GRANT_ACCESS_SENTINEL_s7",
                    "refresh_token": "GRANT_REFRESH_SENTINEL_s7",
                    "expires_in": 3600,
                })),
            )
            .await;
        harness
            .mount(
                "GET",
                "/validate",
                ok(serde_json::json!({
                    "client_id": CLIENT_ID,
                    "login": "streamer",
                    "user_id": SELF_USER_ID,
                    "scopes": [],
                    "expires_in": 3600,
                })),
            )
            .await;
        harness
            .mount(
                "GET",
                "/helix/users",
                ok(serde_json::json!({ "data": [{ "id": SELF_USER_ID, "login": "streamer" }] })),
            )
            .await;
        harness
            .mount(
                "POST",
                "/revoke",
                ResponseTemplate::new(reqwest::StatusCode::OK),
            )
            .await;
        harness
    }

    fn quick_attempt(harness: &BotHarness) -> BotDeviceCodeAttempt {
        BotDeviceCodeAttempt {
            flow: TwitchAuthFlow::new(
                oauth_client_at(&harness.server.uri(), CLIENT_ID),
                helix_gateway_at(&harness.server.uri()),
                TwitchAuthFlowConfig {
                    role: TwitchAccountRole::Bot,
                    timing: DeviceTiming {
                        poll_interval: Some(QUICK_POLL),
                        ..DeviceTiming::default()
                    },
                },
            ),
            bot: Arc::clone(&harness.bot),
        }
    }

    async fn completed(
        harness: &BotHarness,
        cancelled: SignInCancelled,
    ) -> Result<(), PlatformError> {
        let mut attempt = Box::new(quick_attempt(harness));
        attempt.start().await.unwrap();
        tokio::time::timeout(HANG_GUARD, attempt.complete(cancelled))
            .await
            .expect("complete must end on its own")
    }

    fn never() -> SignInCancelled {
        Box::pin(std::future::pending())
    }

    struct HeldPoll(Arc<Notify>);

    impl Respond for HeldPoll {
        fn respond(&self, _: &Request) -> ResponseTemplate {
            self.0.notify_one();
            ResponseTemplate::new(reqwest::StatusCode::OK).set_delay(HANG_GUARD * 2)
        }
    }

    mod start {
        use super::*;

        #[tokio::test]
        async fn requests_bot_scopes() {
            let harness = device_harness().await;

            BotDeviceCodeSignIn::new(Arc::clone(&harness.bot))
                .attempt()
                .start()
                .await
                .unwrap();

            let body =
                String::from_utf8_lossy(&harness.requests_to("/device").await[0].body).into_owned();
            let requested = reqwest::Url::parse(&format!("http://form.invalid/?{body}"))
                .unwrap()
                .query_pairs()
                .find(|(key, _)| key == "scopes")
                .map(|(_, value)| value.into_owned());
            assert_eq!(requested, Some(TWITCH_BOT_SCOPES.join(" ")));
        }
    }

    mod complete {
        use super::*;

        #[tokio::test]
        async fn ends_cancelled_without_poll_or_store_when_cancelled_before_first_poll() {
            let harness = device_harness().await;
            let mut attempt = BotDeviceCodeSignIn::new(Arc::clone(&harness.bot)).attempt();
            attempt.start().await.unwrap();

            let outcome = attempt.complete(Box::pin(std::future::ready(()))).await;

            assert!(
                matches!(
                    outcome,
                    Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled))
                ),
                "{outcome:?}"
            );
            assert!(harness.requests_to("/token").await.is_empty());
            assert!(harness.repo.raw(TWITCH_BOT_CREDENTIAL_ID).is_none());
        }

        #[tokio::test]
        async fn refuses_streamer_own_account() {
            let harness = granting_streamer_account().await;

            let outcome = completed(&harness, never()).await;

            assert!(
                matches!(
                    outcome,
                    Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Refused))
                ),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn ends_cancelled_without_storing_when_cancelled_during_poll() {
            let harness = device_harness().await;
            let polled = Arc::new(Notify::new());
            Mock::given(path("/token"))
                .respond_with(HeldPoll(Arc::clone(&polled)))
                .mount(&harness.server)
                .await;
            let reached = Arc::clone(&polled);
            let cancelled: SignInCancelled = Box::pin(async move { reached.notified().await });

            let outcome = completed(&harness, cancelled).await;

            assert!(
                matches!(
                    outcome,
                    Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled))
                ),
                "{outcome:?}"
            );
            assert!(harness.repo.raw(TWITCH_BOT_CREDENTIAL_ID).is_none());
        }
    }
}
