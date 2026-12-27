use crate::error::TwitchError;
use forge_platform_core::{DeviceAuthEnd, PlatformError};
use forge_types::OAuthToken;
use tracing::debug;

use super::{BotStatus, TwitchBotAccount};
use crate::auth::{TwitchAccountRole, TwitchAuthBundle, TwitchAuthFlow, TwitchAuthFlowConfig};
use crate::credentials::{TWITCH_BOT_CREDENTIAL_ID, load, store_at};

impl From<PlatformError> for TwitchError {
    fn from(error: PlatformError) -> Self {
        match error {
            PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled) => Self::BotLoginCancelled,
            PlatformError::DeviceAuthEnded(DeviceAuthEnd::Denied) => Self::BotLoginDenied,
            PlatformError::DeviceAuthEnded(DeviceAuthEnd::Expired) => Self::BotLoginExpired,
            other => Self::Platform(other),
        }
    }
}

impl TwitchBotAccount {
    pub(super) fn new_flow(&self) -> TwitchAuthFlow {
        TwitchAuthFlow::new(
            self.oauth.clone(),
            self.helix.clone(),
            TwitchAuthFlowConfig {
                role: TwitchAccountRole::Bot,
                ..TwitchAuthFlowConfig::default()
            },
        )
    }

    pub(crate) async fn adopt_grant(
        &self,
        bundle: TwitchAuthBundle,
    ) -> Result<BotStatus, TwitchError> {
        let broadcaster = match load(self.repo.as_ref()).await {
            Ok(broadcaster) => broadcaster,
            Err(e) => {
                self.revoke_pair(&bundle.access_token, bundle.refresh_token.as_ref())
                    .await;
                return Err(TwitchError::CredentialStorage(e));
            }
        };
        if broadcaster.is_some_and(|stored| stored.user_id == bundle.user_info.id) {
            self.revoke_pair(&bundle.access_token, bundle.refresh_token.as_ref())
                .await;
            return Err(TwitchError::SameAsBroadcaster);
        }

        if let Err(e) = store_at(self.repo.as_ref(), TWITCH_BOT_CREDENTIAL_ID, &bundle).await {
            self.revoke_pair(&bundle.access_token, bundle.refresh_token.as_ref())
                .await;
            return Err(TwitchError::CredentialStorage(e));
        }
        let status = BotStatus::Connected {
            login: bundle.user_info.login,
        };
        self.set_state(status.clone(), Some(bundle.user_info.id));
        self.refresh_moderator_status().await;
        Ok(status)
    }

    pub async fn logout(&self) -> Result<(), TwitchError> {
        self.manager
            .revoke_and_clear(|stored| async move {
                self.revoke_pair(&stored.access_token, stored.refresh_token.as_ref())
                    .await;
            })
            .await
            .map_err(TwitchError::BotCredentialsNotCleared)?;
        self.set_state(BotStatus::NotConnected, None);
        Ok(())
    }

    async fn revoke_pair(&self, access: &OAuthToken, refresh: Option<&OAuthToken>) {
        self.revoke(access).await;
        if let Some(refresh) = refresh {
            self.revoke(refresh).await;
        }
    }

    async fn revoke(&self, token: &OAuthToken) {
        match self.oauth.revoke(token).await {
            Ok(()) => debug!("bot token revoked"),
            Err(e) => debug!(error = %e, "bot token revoke failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rstest::rstest;
    use wiremock::ResponseTemplate;

    use super::*;
    use crate::credentials::TWITCH_CREDENTIAL_ID;
    use crate::test_support::bot_account::{
        BOT_ACCESS, BOT_LOGIN, BOT_REFRESH, BOT_USER_ID, BotHarness, KeyedRepo,
    };
    use crate::test_support::{SELF_USER_ID, TOKEN_SENTINEL};
    use crate::vocabulary::event_kinds::BOT_STATUS_CHANGED as BOT_STATUS_CHANGED_KIND;

    const ROTATED_BOT_ACCESS: &str = "ROTATED_BOT_ACCESS_q4x";
    const ROTATED_BOT_REFRESH: &str = "ROTATED_BOT_REFRESH_q4x";
    const GRANT_ACCESS: &str = "GRANT_ACCESS_SENTINEL_p3";
    const GRANT_REFRESH: &str = "GRANT_REFRESH_SENTINEL_p3";

    async fn revoked_tokens(harness: &BotHarness) -> Vec<String> {
        harness
            .requests_to("/revoke")
            .await
            .iter()
            .map(|request| String::from_utf8_lossy(&request.body).into_owned())
            .collect()
    }

    async fn revoked_pair(harness: &BotHarness, access: &str, refresh: &str) -> bool {
        let revoked = revoked_tokens(harness).await;
        revoked.len() == 2
            && revoked.iter().any(|body| body.contains(access))
            && revoked.iter().any(|body| body.contains(refresh))
    }

    async fn revoking(harness: BotHarness, status: reqwest::StatusCode) -> BotHarness {
        harness
            .mount("POST", "/revoke", ResponseTemplate::new(status))
            .await;
        harness
    }

    fn offline_store() -> forge_storage::StorageError {
        forge_storage::StorageError::Connection {
            reason: "offline".to_owned(),
        }
    }

    fn grant_for(user_id: &str, login: &str) -> TwitchAuthBundle {
        TwitchAuthBundle {
            access_token: OAuthToken::new(GRANT_ACCESS),
            refresh_token: Some(OAuthToken::new(GRANT_REFRESH)),
            user_info: crate::auth::UserInfo {
                id: user_id.to_owned(),
                login: login.to_owned(),
            },
            expires_at: None,
        }
    }

    mod logout {
        use super::*;

        async fn logged_out() -> (BotHarness, Option<String>) {
            let harness = revoking(BotHarness::connected().await, reqwest::StatusCode::OK).await;
            let broadcaster_before = harness.repo.raw(TWITCH_CREDENTIAL_ID);
            harness.bot.logout().await.unwrap();
            (harness, broadcaster_before)
        }

        #[tokio::test]
        async fn revokes_both_bot_tokens() {
            let (harness, _) = logged_out().await;

            assert!(revoked_pair(&harness, BOT_ACCESS, BOT_REFRESH).await);
        }

        #[tokio::test]
        async fn never_revokes_streamer_token() {
            let (harness, _) = logged_out().await;

            let revoked = revoked_tokens(&harness).await;
            assert!(
                revoked.iter().all(|body| !body.contains(TOKEN_SENTINEL)),
                "{revoked:?}"
            );
        }

        #[tokio::test]
        async fn deletes_only_bot_row() {
            let (harness, broadcaster_before) = logged_out().await;

            assert_eq!(
                (
                    harness.repo.raw(TWITCH_BOT_CREDENTIAL_ID),
                    harness.repo.raw(TWITCH_CREDENTIAL_ID)
                ),
                (None, broadcaster_before)
            );
        }

        #[tokio::test]
        async fn reports_not_cleared_when_credentials_unreadable() {
            let harness = BotHarness::connected().await;
            harness.repo.fail_loads_with(offline_store);

            let result = harness.bot.logout().await;

            assert!(
                matches!(result, Err(TwitchError::BotCredentialsNotCleared(_)))
                    && harness.repo.raw(TWITCH_BOT_CREDENTIAL_ID).is_some(),
                "{result:?}"
            );
        }

        #[tokio::test]
        async fn forgets_bot_when_twitch_cannot_revoke() {
            let harness = revoking(
                BotHarness::connected().await,
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
            )
            .await;

            harness.bot.logout().await.unwrap();

            let last_status = harness
                .bus
                .of_kind(BOT_STATUS_CHANGED_KIND)
                .pop()
                .unwrap()
                .payload;
            assert_eq!(
                (
                    harness.repo.raw(TWITCH_BOT_CREDENTIAL_ID),
                    harness.bot.current_status(),
                    harness.bot.connected_user_id(),
                    last_status
                ),
                (
                    None,
                    BotStatus::NotConnected,
                    None,
                    serde_json::json!({"status": "not_connected", "login": null, "moderator": "unknown"})
                )
            );
        }

        #[test]
        fn revokes_rotated_pair_when_racing_refresh() {
            forge_test_support::run_with_quiescence(|quiet| async move {
                use crate::auth::TWITCH_BOT_SCOPES;
                use crate::test_support::bot_account::{CLIENT_ID, StoreGate};

                let gate = StoreGate::armed();
                let harness = BotHarness::with_bot_row_gated_by(Arc::clone(&gate)).await;
                harness
                    .mount(
                        "POST",
                        "/token",
                        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(
                            serde_json::json!({
                                "access_token": ROTATED_BOT_ACCESS,
                                "refresh_token": ROTATED_BOT_REFRESH,
                                "expires_in": 14400,
                            }),
                        ),
                    )
                    .await;
                let harness = revoking(harness, reqwest::StatusCode::OK).await;
                let refreshing = tokio::spawn({
                    let bot = Arc::clone(&harness.bot);
                    async move { bot.manager.refresh(&OAuthToken::new(BOT_ACCESS)).await }
                });
                gate.arrival().await;
                let logging_out = tokio::spawn({
                    let bot = Arc::clone(&harness.bot);
                    async move { bot.logout().await }
                });
                quiet.reached().await;
                gate.open();
                refreshing.await.unwrap().unwrap();
                logging_out.await.unwrap().unwrap();
                harness
                    .mount_validate(200, TWITCH_BOT_SCOPES, CLIENT_ID)
                    .await;

                harness.bot.sync_status().await;

                let revoked = revoked_tokens(&harness).await;
                assert_eq!(
                    (
                        harness.repo.raw(TWITCH_BOT_CREDENTIAL_ID),
                        harness.bot.current_status(),
                        revoked.iter().any(|body| body.contains(ROTATED_BOT_ACCESS)),
                        revoked
                            .iter()
                            .any(|body| body.contains(ROTATED_BOT_REFRESH)),
                    ),
                    (None, BotStatus::NotConnected, true, true)
                );
            });
        }
    }

    mod login_error {
        use super::*;

        #[rstest]
        #[case::cancelled(DeviceAuthEnd::Cancelled, TwitchError::BotLoginCancelled)]
        #[case::denied(DeviceAuthEnd::Denied, TwitchError::BotLoginDenied)]
        #[case::expired(DeviceAuthEnd::Expired, TwitchError::BotLoginExpired)]
        fn maps_device_auth_end(#[case] end: DeviceAuthEnd, #[case] expected: TwitchError) {
            let mapped = TwitchError::from(PlatformError::DeviceAuthEnded(end));

            assert_eq!(
                std::mem::discriminant(&mapped),
                std::mem::discriminant(&expected)
            );
        }

        #[test]
        fn keeps_other_platform_failure_as_platform() {
            let mapped = TwitchError::from(PlatformError::Auth {
                reason: "refused".to_owned(),
            });

            assert!(matches!(mapped, TwitchError::Platform(_)), "{mapped:?}");
        }
    }

    mod adopt_grant {
        use super::*;

        type FailStage = fn(&KeyedRepo, fn() -> forge_storage::StorageError);

        async fn adopting_streamer_account()
        -> (BotHarness, Option<String>, Result<BotStatus, TwitchError>) {
            let harness =
                revoking(BotHarness::without_bot_row().await, reqwest::StatusCode::OK).await;
            let broadcaster_before = harness.repo.raw(TWITCH_CREDENTIAL_ID);
            let result = harness
                .bot
                .adopt_grant(grant_for(SELF_USER_ID, "streamer"))
                .await;
            (harness, broadcaster_before, result)
        }

        async fn adopting_with_failing(
            fail_stage: FailStage,
        ) -> (BotHarness, Result<BotStatus, TwitchError>) {
            let harness =
                revoking(BotHarness::without_bot_row().await, reqwest::StatusCode::OK).await;
            fail_stage(&harness.repo, offline_store);
            let result = harness
                .bot
                .adopt_grant(grant_for("9001", "other_account"))
                .await;
            (harness, result)
        }

        #[tokio::test]
        async fn refuses_streamer_account() {
            let (_, _, result) = adopting_streamer_account().await;

            assert!(
                matches!(result, Err(TwitchError::SameAsBroadcaster)),
                "{result:?}"
            );
        }

        #[tokio::test]
        async fn revokes_streamer_account_grant() {
            let (harness, _, _) = adopting_streamer_account().await;

            assert!(revoked_pair(&harness, GRANT_ACCESS, GRANT_REFRESH).await);
        }

        #[tokio::test]
        async fn stores_nothing_for_streamer_account() {
            let (harness, broadcaster_before, _) = adopting_streamer_account().await;

            assert_eq!(
                (
                    harness.repo.raw(TWITCH_BOT_CREDENTIAL_ID),
                    harness.repo.raw(TWITCH_CREDENTIAL_ID),
                    harness.bot.current_status()
                ),
                (None, broadcaster_before, BotStatus::NotConnected)
            );
        }

        #[rstest]
        #[case::load(KeyedRepo::fail_loads_with)]
        #[case::store(KeyedRepo::fail_stores_with)]
        #[tokio::test]
        async fn fails_without_bot_row_when_storage_fails(#[case] fail_stage: FailStage) {
            let (harness, result) = adopting_with_failing(fail_stage).await;

            assert!(
                matches!(result, Err(TwitchError::CredentialStorage(_)))
                    && harness.repo.raw(TWITCH_BOT_CREDENTIAL_ID).is_none(),
                "{result:?}"
            );
        }

        #[rstest]
        #[case::load(KeyedRepo::fail_loads_with)]
        #[case::store(KeyedRepo::fail_stores_with)]
        #[tokio::test]
        async fn revokes_grant_when_storage_fails(#[case] fail_stage: FailStage) {
            let (harness, _) = adopting_with_failing(fail_stage).await;

            assert!(revoked_pair(&harness, GRANT_ACCESS, GRANT_REFRESH).await);
        }

        #[tokio::test]
        async fn connects_other_account_as_bot() {
            let harness = BotHarness::without_bot_row().await;

            let status = harness
                .bot
                .adopt_grant(grant_for(BOT_USER_ID, BOT_LOGIN))
                .await
                .unwrap();

            let expected = BotStatus::Connected {
                login: BOT_LOGIN.to_owned(),
            };
            assert_eq!(
                (
                    status,
                    harness.bot.current_status(),
                    harness.bot.connected_user_id()
                ),
                (expected.clone(), expected, Some(BOT_USER_ID.to_owned()))
            );
        }

        #[tokio::test]
        async fn stores_bot_row_without_revoking() {
            let harness = BotHarness::without_bot_row().await;

            harness
                .bot
                .adopt_grant(grant_for(BOT_USER_ID, BOT_LOGIN))
                .await
                .unwrap();

            let stored =
                crate::credentials::load_at(harness.repo.as_ref(), TWITCH_BOT_CREDENTIAL_ID)
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(
                (
                    stored.user_id.as_str(),
                    stored.access_token.expose(),
                    harness.requests_to("/revoke").await.len()
                ),
                (BOT_USER_ID, GRANT_ACCESS, 0)
            );
        }

        #[tokio::test]
        async fn keeps_streamer_row_for_other_account() {
            let harness = BotHarness::without_bot_row().await;

            harness
                .bot
                .adopt_grant(grant_for(BOT_USER_ID, BOT_LOGIN))
                .await
                .unwrap();

            let streamer = crate::credentials::load(harness.repo.as_ref())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(streamer.user_id, SELF_USER_ID);
        }
    }
}
