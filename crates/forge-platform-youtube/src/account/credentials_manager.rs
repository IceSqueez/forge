use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use forge_platform_core::{
    CredentialState, CredentialStateTracker, PlatformError, SingleFlightRefresh, TokenRotation,
    credential_storage_error, expires_within_refresh_buffer, reauth_required,
};
use forge_storage::{CredentialId, CredentialsRepo};
use time::{Duration, OffsetDateTime};
use tokio::sync::watch;

use crate::account::auth::{NO_CHANNEL_FOUND, YouTubeAuthBundle, fetch_own_channel};
use crate::account::credentials::{
    DEFAULT_ACCESS_TOKEN_LIFETIME_SECS, YOUTUBE_CREDENTIAL_ID, YouTubeBroadcaster,
    YouTubeCredentials,
};
use crate::account::oauth_client::GoogleOAuthClient;
use crate::api::data_api::YouTubeDataApi;

use crate::vocabulary::INTEGRATION_ID as PLATFORM;

pub struct YouTubeCredentialsManager {
    refresh: SingleFlightRefresh<YouTubeRotation>,
    api: YouTubeDataApi,
}

struct YouTubeRotation {
    store: CredentialStore,
    oauth: GoogleOAuthClient,
}

impl YouTubeCredentialsManager {
    pub fn new(
        repo: Arc<dyn CredentialsRepo>,
        oauth: GoogleOAuthClient,
        api: YouTubeDataApi,
    ) -> Self {
        Self {
            refresh: SingleFlightRefresh::new(YouTubeRotation {
                store: CredentialStore {
                    repo,
                    expiry_tx: watch::channel(None).0,
                },
                oauth,
            }),
            api,
        }
    }

    fn store(&self) -> &CredentialStore {
        &self.refresh.rotation().store
    }

    pub(crate) fn subscribe_expiry(&self) -> watch::Receiver<Option<SystemTime>> {
        self.store().expiry_tx.subscribe()
    }

    pub(crate) fn credential_state(&self) -> &CredentialStateTracker {
        self.refresh.credential_state()
    }

    pub(crate) fn oauth_client(&self) -> &GoogleOAuthClient {
        &self.refresh.rotation().oauth
    }

    pub(crate) fn data_api(&self) -> &YouTubeDataApi {
        &self.api
    }

    pub async fn load(&self) -> Result<Option<YouTubeCredentials>, PlatformError> {
        self.store().load().await
    }

    pub async fn broadcaster(&self) -> Result<YouTubeBroadcaster, PlatformError> {
        let creds = self.store().require().await?;
        let creds = if creds.identity_pending() {
            self.resolve_identity().await?
        } else {
            creds
        };
        Ok(YouTubeBroadcaster {
            channel_id: creds.channel_id,
            channel_title: creds.channel_title,
        })
    }

    pub async fn save_from_bundle(&self, bundle: YouTubeAuthBundle) -> Result<(), PlatformError> {
        let unix_secs = bundle
            .expires_at
            .duration_since(UNIX_EPOCH)
            .map_err(|e| PlatformError::Auth {
                reason: e.to_string(),
            })?
            .as_secs();
        let expires_at =
            OffsetDateTime::from_unix_timestamp(i64::try_from(unix_secs).unwrap_or(i64::MAX))
                .map_err(|e| PlatformError::Auth {
                    reason: e.to_string(),
                })?;
        let creds = YouTubeCredentials {
            access_token: bundle.access_token,
            refresh_token: bundle.refresh_token,
            client_id: bundle.client_id,
            channel_id: bundle.channel_id,
            channel_title: bundle.channel_title,
            channel_handle: bundle.channel_handle,
            expires_at,
        };
        let _guard = self.refresh.exclusive().await;
        self.store().persist(&creds).await?;
        self.credential_state().report(CredentialState::Valid);
        Ok(())
    }

    pub async fn get_valid_access_token(&self) -> Result<String, PlatformError> {
        self.refresh
            .valid_credential()
            .await
            .map(|creds| creds.access_token.expose().to_owned())
    }

    pub async fn refresh(
        &self,
        failed_access_token: &str,
    ) -> Result<YouTubeCredentials, PlatformError> {
        self.refresh.replace_rejected(failed_access_token).await
    }

    pub(crate) async fn resolve_identity(&self) -> Result<YouTubeCredentials, PlatformError> {
        let creds = self.store().require().await?;
        if !creds.identity_pending() {
            return Ok(creds);
        }

        let token = self.get_valid_access_token().await?;
        let channel =
            fetch_own_channel(&self.api, &token)
                .await?
                .ok_or_else(|| PlatformError::Refused {
                    reason: NO_CHANNEL_FOUND.to_owned(),
                })?;

        let _guard = self.refresh.exclusive().await;
        let mut latest = self.store().require().await?;
        if !latest.identity_pending() {
            return Ok(latest);
        }
        latest.channel_id = channel.id;
        latest.channel_title = channel.snippet.title;
        latest.channel_handle = channel.snippet.custom_url;
        self.store().persist(&latest).await?;
        Ok(latest)
    }

    pub async fn ensure_channel_handle(&self) -> Result<YouTubeCredentials, PlatformError> {
        let creds = self.store().require().await?;
        if creds.channel_handle.is_some() || creds.identity_pending() {
            return Ok(creds);
        }

        let Ok(token) = self.get_valid_access_token().await else {
            return Ok(creds);
        };
        let Ok(Some(channel)) = fetch_own_channel(&self.api, &token).await else {
            return Ok(creds);
        };
        let Some(handle) = channel.snippet.custom_url else {
            return Ok(creds);
        };

        let _guard = self.refresh.exclusive().await;
        let mut latest = self.store().require().await?;
        latest.channel_handle = Some(handle);
        self.store().persist(&latest).await?;
        Ok(latest)
    }

    pub async fn revoke_grants(&self) -> Result<(), PlatformError> {
        let _guard = self.refresh.exclusive().await;
        let Some(stored) = self.store().load().await? else {
            return Ok(());
        };
        let outcome = self
            .oauth_client()
            .revoke_until_dead(stored.refresh_token.expose())
            .await;
        match &outcome {
            Ok(()) => tracing::info!("youtube grant revoked"),
            Err(PlatformError::Http { status, .. }) => {
                tracing::warn!(status = *status, "youtube grant revoke failed");
            }
            Err(error) => tracing::warn!(error = %error, "youtube grant revoke failed"),
        }
        outcome
    }

    pub async fn clear(&self) -> Result<(), PlatformError> {
        let _guard = self.refresh.exclusive().await;
        self.store().clear().await?;
        self.credential_state().report(CredentialState::Valid);
        Ok(())
    }
}

#[async_trait]
impl TokenRotation for YouTubeRotation {
    type Credential = YouTubeCredentials;

    fn platform(&self) -> &'static str {
        PLATFORM
    }

    async fn load(&self) -> Result<Option<YouTubeCredentials>, PlatformError> {
        self.store.load().await
    }

    fn access_token<'a>(&self, credential: &'a YouTubeCredentials) -> &'a str {
        credential.access_token.expose()
    }

    fn near_expiry(&self, credential: &YouTubeCredentials) -> bool {
        expires_within_refresh_buffer(credential.expires_at)
    }

    async fn rotate(
        &self,
        existing: YouTubeCredentials,
    ) -> Result<YouTubeCredentials, PlatformError> {
        let grant = self.oauth.refresh(existing.refresh_token.expose()).await?;
        let expires_in = i64::try_from(
            grant
                .expires_in
                .unwrap_or(DEFAULT_ACCESS_TOKEN_LIFETIME_SECS),
        )
        .unwrap_or(i64::MAX);
        let expires_at = OffsetDateTime::now_utc()
            .checked_add(Duration::seconds(expires_in))
            .ok_or_else(|| PlatformError::MalformedResponse {
                reason: "token lifetime out of range".to_owned(),
            })?;
        let updated = YouTubeCredentials {
            access_token: grant.access_token,
            refresh_token: grant.refresh_token.unwrap_or(existing.refresh_token),
            client_id: existing.client_id,
            channel_id: existing.channel_id,
            channel_title: existing.channel_title,
            channel_handle: existing.channel_handle,
            expires_at,
        };
        self.store.persist(&updated).await?;
        Ok(updated)
    }
}

struct CredentialStore {
    repo: Arc<dyn CredentialsRepo>,
    expiry_tx: watch::Sender<Option<SystemTime>>,
}

impl CredentialStore {
    async fn load(&self) -> Result<Option<YouTubeCredentials>, PlatformError> {
        let Some(json) = self
            .repo
            .load(&CredentialId::new(YOUTUBE_CREDENTIAL_ID))
            .await
            .map_err(|e| credential_storage_error(PLATFORM, e.stored_secret_unrecoverable(), e))?
        else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_str(&json)?))
    }

    async fn require(&self) -> Result<YouTubeCredentials, PlatformError> {
        self.load().await?.ok_or_else(|| reauth_required(PLATFORM))
    }

    async fn persist(&self, creds: &YouTubeCredentials) -> Result<(), PlatformError> {
        let json = serde_json::to_string(creds)?;
        self.repo
            .store(&CredentialId::new(YOUTUBE_CREDENTIAL_ID), &json)
            .await
            .map_err(|e| credential_storage_error(PLATFORM, e.stored_secret_unrecoverable(), e))?;
        self.expiry_tx
            .send_replace(Some(SystemTime::from(creds.expires_at)));
        Ok(())
    }

    async fn clear(&self) -> Result<(), PlatformError> {
        self.repo
            .delete(&CredentialId::new(YOUTUBE_CREDENTIAL_ID))
            .await
            .map_err(|e| credential_storage_error(PLATFORM, e.stored_secret_unrecoverable(), e))?;
        self.expiry_tx.send_replace(None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::test_support::MemoryCredentials;

    use std::sync::Arc;
    use std::time::{Duration as StdDuration, SystemTime};

    use async_trait::async_trait;
    use forge_platform_core::PlatformError;
    use forge_storage::{CredentialId, CredentialsRepo, StorageError};
    use forge_types::OAuthToken;
    use serde_json::json;
    use time::{Duration, OffsetDateTime};

    use super::YouTubeCredentialsManager;
    use crate::account::auth::YouTubeAuthBundle;
    use crate::account::credentials::{
        DEFAULT_ACCESS_TOKEN_LIFETIME_SECS, YOUTUBE_CREDENTIAL_ID, YouTubeCredentials,
    };
    use crate::api::quota_state::SharedQuota;
    use crate::endpoints_test_support::{
        CapturingPublisher, ReplyGate, StubReply, StubServer, data_api_with, oauth_client_at,
        unreachable_data_api, unreachable_oauth_client, used_today,
    };

    const TOKEN_PATH: &str = "/token";
    const CHANNELS_PATH: &str = "/channels";
    const EXISTING_ACCESS: &str = "ya29.existing";
    const EXISTING_REFRESH: &str = "1//existing_refresh";
    const REFRESHED_ACCESS: &str = "ya29.refreshed";
    const ROTATED_REFRESH: &str = "1//rotated_refresh";
    const SECOND_ACCESS: &str = "ya29.second_refresh";
    const REQUEST_FAIL_KIND: &str = "request.fail";
    const CONCURRENT_CALLERS: usize = 4;

    fn repo_with_creds(creds: &YouTubeCredentials) -> Arc<MemoryCredentials> {
        Arc::new(MemoryCredentials::holding(
            YOUTUBE_CREDENTIAL_ID,
            &serde_json::to_string(creds).unwrap(),
        ))
    }

    fn stored_creds(repo: &MemoryCredentials) -> Option<YouTubeCredentials> {
        repo.stored(YOUTUBE_CREDENTIAL_ID)
            .and_then(|bundle| serde_json::from_str(&bundle).ok())
    }

    struct PanickingRepo;

    #[async_trait]
    impl CredentialsRepo for PanickingRepo {
        async fn store(&self, _: &CredentialId, _: &str) -> Result<(), StorageError> {
            Ok(())
        }

        async fn load(&self, _: &CredentialId) -> Result<Option<String>, StorageError> {
            panic!("credential store crashed")
        }

        async fn delete(&self, _: &CredentialId) -> Result<bool, StorageError> {
            Ok(false)
        }

        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            Ok(Vec::new())
        }

        async fn last_refresh(
            &self,
            _: &CredentialId,
        ) -> Result<Option<OffsetDateTime>, StorageError> {
            Ok(None)
        }

        async fn mark_refreshed(&self, _: &CredentialId) -> Result<(), StorageError> {
            Ok(())
        }
    }

    struct LoadFailsRepo(fn() -> StorageError);

    #[async_trait]
    impl CredentialsRepo for LoadFailsRepo {
        async fn store(&self, _: &CredentialId, _: &str) -> Result<(), StorageError> {
            Ok(())
        }

        async fn load(&self, _: &CredentialId) -> Result<Option<String>, StorageError> {
            Err((self.0)())
        }

        async fn delete(&self, _: &CredentialId) -> Result<bool, StorageError> {
            Ok(false)
        }

        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            Ok(Vec::new())
        }

        async fn last_refresh(
            &self,
            _: &CredentialId,
        ) -> Result<Option<OffsetDateTime>, StorageError> {
            Ok(None)
        }

        async fn mark_refreshed(&self, _: &CredentialId) -> Result<(), StorageError> {
            Ok(())
        }
    }

    fn stub_creds(expires_at: OffsetDateTime) -> YouTubeCredentials {
        YouTubeCredentials {
            access_token: OAuthToken::new(EXISTING_ACCESS),
            refresh_token: OAuthToken::new(EXISTING_REFRESH),
            client_id: "test_client_id".to_owned(),
            channel_id: "UCtest123".to_owned(),
            channel_title: "Test Channel".to_owned(),
            channel_handle: None,
            expires_at,
        }
    }

    fn fresh() -> YouTubeCredentials {
        stub_creds(OffsetDateTime::now_utc() + Duration::hours(1))
    }

    fn near_expiry() -> YouTubeCredentials {
        stub_creds(OffsetDateTime::now_utc() + Duration::seconds(60))
    }

    fn refreshed_grant(access: &str) -> StubReply {
        StubReply::ok(&json!({
            "access_token": access,
            "refresh_token": ROTATED_REFRESH,
            "expires_in": 3599,
            "token_type": "Bearer"
        }))
    }

    fn channel_with_handle(handle: &str) -> StubReply {
        StubReply::ok(&json!({
            "items": [{ "id": "UCtest123", "snippet": { "title": "Test Channel", "customUrl": handle } }]
        }))
    }

    struct Rig {
        server: StubServer,
        repo: Arc<MemoryCredentials>,
        quota: SharedQuota,
        bus: Arc<CapturingPublisher>,
        manager: Arc<YouTubeCredentialsManager>,
    }

    async fn rig(creds: &YouTubeCredentials) -> Rig {
        let server = StubServer::start().await;
        let repo = repo_with_creds(creds);
        let quota = SharedQuota::default();
        let bus = Arc::new(CapturingPublisher::default());
        let manager = Arc::new(YouTubeCredentialsManager::new(
            repo.clone(),
            oauth_client_at(&server.uri()),
            data_api_with(&server.uri(), quota.clone(), bus.clone()),
        ));
        Rig {
            server,
            repo,
            quota,
            bus,
            manager,
        }
    }

    #[tokio::test]
    async fn load_returns_none_when_no_row() {
        let manager = YouTubeCredentialsManager::new(
            Arc::new(MemoryCredentials::default()),
            unreachable_oauth_client(),
            unreachable_data_api(),
        );

        assert!(manager.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn load_of_an_undecryptable_stored_credential_asks_youtube_for_reauth() {
        let manager = YouTubeCredentialsManager::new(
            Arc::new(LoadFailsRepo(|| StorageError::Decryption)),
            unreachable_oauth_client(),
            unreachable_data_api(),
        );

        let err = manager.load().await.unwrap_err();

        assert!(
            matches!(&err, PlatformError::ReauthRequired { platform } if platform == "youtube"),
            "got {err:?}"
        );
    }

    #[tokio::test]
    async fn save_from_bundle_persists_credentials() {
        let repo = Arc::new(MemoryCredentials::default());
        let manager = YouTubeCredentialsManager::new(
            repo.clone(),
            unreachable_oauth_client(),
            unreachable_data_api(),
        );
        let bundle = YouTubeAuthBundle {
            access_token: OAuthToken::new("ya29.bundle"),
            refresh_token: OAuthToken::new("1//bundle_refresh"),
            channel_id: "UCbundle".to_owned(),
            channel_title: "Bundle Channel".to_owned(),
            channel_handle: Some("@bundle_channel".to_owned()),
            client_id: "bundle_cid".to_owned(),
            expires_at: SystemTime::now() + StdDuration::from_secs(3600),
        };

        manager.save_from_bundle(bundle).await.unwrap();

        let stored = stored_creds(&repo).unwrap();
        assert_eq!(
            (
                stored.access_token.expose(),
                stored.refresh_token.expose(),
                stored.channel_id.as_str(),
                stored.client_id.as_str()
            ),
            ("ya29.bundle", "1//bundle_refresh", "UCbundle", "bundle_cid")
        );
    }

    #[tokio::test]
    async fn the_expiry_watch_follows_a_persist_and_a_clear() {
        let repo = Arc::new(MemoryCredentials::default());
        let manager = YouTubeCredentialsManager::new(
            repo.clone(),
            unreachable_oauth_client(),
            unreachable_data_api(),
        );
        let expiry = manager.subscribe_expiry();
        let initial = *expiry.borrow();

        manager
            .save_from_bundle(YouTubeAuthBundle {
                access_token: OAuthToken::new("ya29.bundle"),
                refresh_token: OAuthToken::new("1//bundle_refresh"),
                channel_id: "UCbundle".to_owned(),
                channel_title: "Bundle Channel".to_owned(),
                channel_handle: None,
                client_id: "bundle_cid".to_owned(),
                expires_at: SystemTime::now() + StdDuration::from_secs(3600),
            })
            .await
            .unwrap();
        let persisted = stored_creds(&repo).unwrap().expires_at;
        let after_persist = *expiry.borrow();
        manager.clear().await.unwrap();
        let after_clear = *expiry.borrow();

        assert_eq!(
            (initial, after_persist, after_clear),
            (None, Some(SystemTime::from(persisted)), None)
        );
    }

    #[tokio::test]
    async fn a_refresh_publishes_the_new_expiry_on_the_watch() {
        let rig = rig(&near_expiry()).await;
        rig.server
            .reply_always(TOKEN_PATH, refreshed_grant(REFRESHED_ACCESS));
        let expiry = rig.manager.subscribe_expiry();

        rig.manager.get_valid_access_token().await.unwrap();

        let persisted = stored_creds(&rig.repo).unwrap().expires_at;
        assert_eq!(*expiry.borrow(), Some(SystemTime::from(persisted)));
    }

    #[tokio::test]
    async fn a_refresh_response_without_expires_in_assumes_the_default_lifetime() {
        let rig = rig(&fresh()).await;
        rig.server.reply_always(
            TOKEN_PATH,
            StubReply::ok(&json!({ "access_token": "ya29.new_access", "token_type": "Bearer" })),
        );
        let lifetime = Duration::seconds(DEFAULT_ACCESS_TOKEN_LIFETIME_SECS as i64);

        let before = OffsetDateTime::now_utc();
        rig.manager.refresh(EXISTING_ACCESS).await.unwrap();
        let after = OffsetDateTime::now_utc();

        let expires_at = stored_creds(&rig.repo).unwrap().expires_at;
        assert!(
            expires_at >= before + lifetime && expires_at <= after + lifetime,
            "expiry must be refresh time plus the default lifetime"
        );
    }

    #[tokio::test]
    async fn get_valid_access_token_returns_existing_when_fresh() {
        let rig = rig(&fresh()).await;

        let token = rig.manager.get_valid_access_token().await.unwrap();

        assert_eq!(
            (token.as_str(), rig.server.request_count(TOKEN_PATH)),
            (EXISTING_ACCESS, 0)
        );
    }

    #[tokio::test]
    async fn get_valid_access_token_refreshes_and_persists_a_token_near_expiry() {
        let rig = rig(&near_expiry()).await;
        rig.server
            .reply_always(TOKEN_PATH, refreshed_grant(REFRESHED_ACCESS));

        let token = rig.manager.get_valid_access_token().await.unwrap();

        let stored = stored_creds(&rig.repo).unwrap();
        assert_eq!(
            (
                token.as_str(),
                stored.access_token.expose(),
                stored.refresh_token.expose()
            ),
            (REFRESHED_ACCESS, REFRESHED_ACCESS, ROTATED_REFRESH)
        );
    }

    #[tokio::test]
    async fn get_valid_access_token_returns_reauth_required_when_no_creds() {
        let manager = YouTubeCredentialsManager::new(
            Arc::new(MemoryCredentials::default()),
            unreachable_oauth_client(),
            unreachable_data_api(),
        );

        let err = manager.get_valid_access_token().await.unwrap_err();

        assert!(
            matches!(err, PlatformError::ReauthRequired { .. }),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn refresh_keeps_the_stored_refresh_token_when_google_omits_it() {
        let rig = rig(&fresh()).await;
        rig.server.reply_always(
            TOKEN_PATH,
            StubReply::ok(&json!({ "access_token": "ya29.new_access", "expires_in": 3599 })),
        );

        rig.manager.refresh(EXISTING_ACCESS).await.unwrap();

        let stored = stored_creds(&rig.repo).unwrap();
        assert_eq!(
            (stored.access_token.expose(), stored.refresh_token.expose()),
            ("ya29.new_access", EXISTING_REFRESH)
        );
    }

    #[tokio::test]
    async fn refresh_of_an_already_replaced_token_returns_the_stored_one_without_a_request() {
        let rig = rig(&fresh()).await;

        let creds = rig.manager.refresh("ya29.long_gone").await.unwrap();

        assert_eq!(
            (
                creds.access_token.expose(),
                rig.server.request_count(TOKEN_PATH)
            ),
            (EXISTING_ACCESS, 0)
        );
    }

    #[tokio::test]
    async fn a_failed_refresh_leaves_the_stored_credentials_untouched() {
        let rig = rig(&near_expiry()).await;
        rig.server.reply_always(
            TOKEN_PATH,
            StubReply::json(
                reqwest::StatusCode::BAD_REQUEST.as_u16(),
                &json!({ "error": "invalid_grant" }),
            ),
        );

        let outcome = rig.manager.get_valid_access_token().await;

        let stored = stored_creds(&rig.repo).unwrap();
        assert_eq!(
            (
                matches!(outcome, Err(PlatformError::ReauthRequired { .. })),
                stored.access_token.expose(),
                stored.refresh_token.expose()
            ),
            (true, EXISTING_ACCESS, EXISTING_REFRESH)
        );
    }

    #[test]
    fn concurrent_token_requests_and_refreshes_share_one_token_post() {
        forge_test_support::run_with_quiescence(|quiet| async move {
            let rig = rig(&near_expiry()).await;
            let gate = Arc::new(ReplyGate::default());
            rig.server.reply_times(
                TOKEN_PATH,
                refreshed_grant(REFRESHED_ACCESS).gated_by(&gate),
                1,
            );
            rig.server
                .reply_always(TOKEN_PATH, refreshed_grant(SECOND_ACCESS));
            let mut callers = Vec::new();
            for caller in 0..CONCURRENT_CALLERS {
                let manager = Arc::clone(&rig.manager);
                callers.push(tokio::spawn(async move {
                    if caller % 2 == 0 {
                        manager.get_valid_access_token().await
                    } else {
                        manager
                            .refresh(EXISTING_ACCESS)
                            .await
                            .map(|c| c.access_token.expose().to_owned())
                    }
                }));
            }
            gate.arrival().await;
            quiet.reached().await;
            gate.open();

            let mut tokens = Vec::new();
            for caller in callers {
                tokens.push(caller.await.unwrap().unwrap());
            }

            assert_eq!(
                (tokens, rig.server.request_count(TOKEN_PATH)),
                (vec![REFRESHED_ACCESS.to_owned(); CONCURRENT_CALLERS], 1)
            );
        });
    }

    #[test]
    fn a_cancelled_waiter_leaves_the_refresh_running_for_the_other_waiters() {
        forge_test_support::run_with_quiescence(|quiet| async move {
            let rig = rig(&near_expiry()).await;
            let gate = Arc::new(ReplyGate::default());
            rig.server.reply_times(
                TOKEN_PATH,
                refreshed_grant(REFRESHED_ACCESS).gated_by(&gate),
                1,
            );
            rig.server
                .reply_always(TOKEN_PATH, refreshed_grant(SECOND_ACCESS));
            let cancelled = tokio::spawn({
                let manager = Arc::clone(&rig.manager);
                async move { manager.get_valid_access_token().await }
            });
            gate.arrival().await;
            cancelled.abort();
            let aborted = cancelled.await.unwrap_err().is_cancelled();
            let survivor = tokio::spawn({
                let manager = Arc::clone(&rig.manager);
                async move { manager.get_valid_access_token().await }
            });
            quiet.reached().await;
            gate.open();

            let token = survivor.await.unwrap().unwrap();

            let stored = stored_creds(&rig.repo).unwrap();
            assert_eq!(
                (
                    aborted,
                    token.as_str(),
                    stored.access_token.expose(),
                    stored.refresh_token.expose(),
                    rig.server.request_count(TOKEN_PATH)
                ),
                (true, REFRESHED_ACCESS, REFRESHED_ACCESS, ROTATED_REFRESH, 1)
            );
        });
    }

    #[test]
    fn clear_during_a_refresh_waits_so_logout_is_never_undone() {
        forge_test_support::run_with_quiescence(|quiet| async move {
            let rig = rig(&near_expiry()).await;
            let gate = Arc::new(ReplyGate::default());
            rig.server.reply_always(
                TOKEN_PATH,
                refreshed_grant(REFRESHED_ACCESS).gated_by(&gate),
            );
            let refreshing = tokio::spawn({
                let manager = Arc::clone(&rig.manager);
                async move { manager.get_valid_access_token().await }
            });
            gate.arrival().await;
            let clearing = tokio::spawn({
                let manager = Arc::clone(&rig.manager);
                async move { manager.clear().await }
            });
            quiet.reached().await;
            let row_while_refresh_in_flight = stored_creds(&rig.repo).is_some();
            gate.open();

            refreshing.await.unwrap().unwrap();
            clearing.await.unwrap().unwrap();

            assert_eq!(
                (
                    row_while_refresh_in_flight,
                    stored_creds(&rig.repo).is_none()
                ),
                (true, true)
            );
        });
    }

    #[tokio::test]
    async fn a_refresh_task_that_dies_reports_an_auth_error() {
        let manager = YouTubeCredentialsManager::new(
            Arc::new(PanickingRepo),
            unreachable_oauth_client(),
            unreachable_data_api(),
        );

        let outcome = manager.refresh(EXISTING_ACCESS).await;

        assert!(
            matches!(outcome, Err(PlatformError::Auth { .. })),
            "{:?}",
            outcome.err()
        );
    }

    #[tokio::test]
    async fn a_refresh_google_refuses_ends_unauthorized_with_reauth_on_the_status() {
        use forge_platform_core::{BuiltinControl, BuiltinStatus, ControlFailure, CredentialState};

        let rig = rig(&near_expiry()).await;
        rig.server.reply_always(
            TOKEN_PATH,
            StubReply::json(
                reqwest::StatusCode::BAD_REQUEST.as_u16(),
                &json!({ "error": "invalid_grant" }),
            ),
        );
        let platform = Arc::new(crate::chat::chat_platform::YouTubePlatform::new(
            data_api_with(&rig.server.uri(), rig.quota.clone(), rig.bus.clone()),
            Arc::clone(&rig.manager),
            crate::chat::ban_ledger_test_support::MemoryBanLedger::shared(),
            crate::YouTubePlatformConfig {
                channel_id: "UCtest123".to_owned(),
                live_chat_id: crate::broadcast::live_chat_id::LiveChatIdHandle::new(),
                active_broadcast_id:
                    crate::broadcast::active_broadcast_id::ActiveBroadcastIdHandle::new(),
                avatars: crate::AvatarBook::default(),
                lookup_wake: crate::BroadcastLookupWake::new(),
                timings: crate::ChatPollTimings::DEFAULT,
            },
        ));
        let bundle =
            crate::builtin::YouTubeIntegrationBundle::new(platform, Arc::clone(&rig.manager));
        crate::builtin::YouTubeIntegrationBundle::start_background_tasks(&bundle);
        let mut revisions = bundle.status_revisions().unwrap();

        let outcome = bundle.refresh_token().await;

        let moved = tokio::time::timeout(std::time::Duration::from_secs(30), revisions.changed())
            .await
            .is_ok();
        assert_eq!(
            (outcome, bundle.credential_state(), moved),
            (
                Err(ControlFailure::Unauthorized),
                CredentialState::ReauthRequired,
                true
            )
        );
    }

    #[tokio::test]
    async fn forgetting_the_account_clears_a_reported_reauth() {
        let rig = rig(&fresh()).await;
        rig.manager
            .credential_state()
            .report(forge_platform_core::CredentialState::ReauthRequired);

        rig.manager.clear().await.unwrap();

        assert_eq!(
            rig.manager.credential_state().current(),
            forge_platform_core::CredentialState::Valid
        );
    }

    #[tokio::test]
    async fn clear_removes_credentials_row() {
        let rig = rig(&fresh()).await;

        rig.manager.clear().await.unwrap();

        assert!(stored_creds(&rig.repo).is_none());
    }

    #[tokio::test]
    async fn the_handle_backfill_persists_the_handle_and_charges_one_unit() {
        let rig = rig(&fresh()).await;
        rig.server
            .reply_always(CHANNELS_PATH, channel_with_handle("@backfilled"));

        let creds = rig.manager.ensure_channel_handle().await.unwrap();

        assert_eq!(
            (
                creds.channel_handle.as_deref(),
                stored_creds(&rig.repo).unwrap().channel_handle.as_deref(),
                used_today(&rig.quota).await
            ),
            (Some("@backfilled"), Some("@backfilled"), 1)
        );
    }

    #[tokio::test]
    async fn the_handle_backfill_keeps_the_token_it_just_refreshed() {
        let rig = rig(&near_expiry()).await;
        rig.server
            .reply_always(TOKEN_PATH, refreshed_grant(REFRESHED_ACCESS));
        rig.server
            .reply_always(CHANNELS_PATH, channel_with_handle("@backfilled"));

        rig.manager.ensure_channel_handle().await.unwrap();

        let stored = stored_creds(&rig.repo).unwrap();
        assert_eq!(
            (
                stored.access_token.expose(),
                stored.refresh_token.expose(),
                stored.channel_handle.as_deref()
            ),
            (REFRESHED_ACCESS, ROTATED_REFRESH, Some("@backfilled"))
        );
    }

    #[tokio::test]
    async fn a_refused_handle_backfill_keeps_the_credentials_and_publishes_request_fail() {
        for status in [
            reqwest::StatusCode::FORBIDDEN.as_u16(),
            reqwest::StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
        ] {
            let rig = rig(&fresh()).await;
            rig.server.reply_always(
                CHANNELS_PATH,
                StubReply::json(
                    status,
                    &json!({ "error": { "code": status, "errors": [{ "reason": "quotaExceeded" }] } }),
                ),
            );

            let creds = rig.manager.ensure_channel_handle().await.unwrap();

            assert_eq!(
                (
                    creds.channel_handle,
                    stored_creds(&rig.repo).unwrap().channel_handle,
                    rig.bus.of_kind(REQUEST_FAIL_KIND).len(),
                    used_today(&rig.quota).await
                ),
                (None, None, 1, 1),
                "{status}"
            );
        }
    }

    #[tokio::test]
    async fn a_handle_backfill_for_an_account_without_a_channel_changes_nothing() {
        for body in [json!({}), json!({ "items": [] })] {
            let rig = rig(&fresh()).await;
            rig.server.reply_always(CHANNELS_PATH, StubReply::ok(&body));

            let creds = rig.manager.ensure_channel_handle().await.unwrap();

            assert_eq!(
                (
                    creds.channel_handle,
                    stored_creds(&rig.repo).unwrap().channel_handle,
                    rig.server.request_count(CHANNELS_PATH)
                ),
                (None, None, 1),
                "{body}"
            );
        }
    }

    fn pending() -> YouTubeCredentials {
        YouTubeCredentials {
            channel_id: String::new(),
            channel_title: String::new(),
            ..fresh()
        }
    }

    fn resolved_channel(id: &str, title: &str, handle: &str) -> StubReply {
        StubReply::ok(&json!({
            "items": [{ "id": id, "snippet": { "title": title, "customUrl": handle } }]
        }))
    }

    fn quota_refusal() -> StubReply {
        let status = reqwest::StatusCode::FORBIDDEN.as_u16();
        StubReply::json(
            status,
            &json!({ "error": { "code": status, "errors": [{ "reason": "quotaExceeded" }] } }),
        )
    }

    fn identity_of(creds: &YouTubeCredentials) -> (String, String, Option<String>) {
        (
            creds.channel_id.clone(),
            creds.channel_title.clone(),
            creds.channel_handle.clone(),
        )
    }

    fn resolved_identity() -> (String, String, Option<String>) {
        (
            "UCresolved".to_owned(),
            "Resolved Channel".to_owned(),
            Some("@resolved".to_owned()),
        )
    }

    #[tokio::test]
    async fn resolve_identity_persists_the_channel_id_title_and_handle() {
        let rig = rig(&pending()).await;
        rig.server.reply_always(
            CHANNELS_PATH,
            resolved_channel("UCresolved", "Resolved Channel", "@resolved"),
        );

        let returned = rig.manager.resolve_identity().await.unwrap();

        assert_eq!(
            (
                identity_of(&returned),
                identity_of(&stored_creds(&rig.repo).unwrap())
            ),
            (resolved_identity(), resolved_identity())
        );
    }

    #[tokio::test]
    async fn resolve_identity_keeps_the_stored_tokens() {
        let rig = rig(&pending()).await;
        rig.server.reply_always(
            CHANNELS_PATH,
            resolved_channel("UCresolved", "Resolved Channel", "@resolved"),
        );

        rig.manager.resolve_identity().await.unwrap();

        let stored = stored_creds(&rig.repo).unwrap();
        assert_eq!(
            (stored.access_token.expose(), stored.refresh_token.expose()),
            (EXISTING_ACCESS, EXISTING_REFRESH)
        );
    }

    #[tokio::test]
    async fn resolve_identity_of_a_resolved_identity_makes_no_lookup() {
        let rig = rig(&fresh()).await;

        let returned = rig.manager.resolve_identity().await.unwrap();

        assert_eq!(
            (
                returned.channel_id.as_str(),
                rig.server.request_count(CHANNELS_PATH),
                used_today(&rig.quota).await
            ),
            ("UCtest123", 0, 0)
        );
    }

    #[tokio::test]
    async fn a_resolve_that_finishes_second_keeps_the_identity_the_first_one_stored() {
        let rig = rig(&pending()).await;
        let gate = Arc::new(ReplyGate::default());
        rig.server.reply_times(
            CHANNELS_PATH,
            resolved_channel("UCslow", "Slow Channel", "@slow").gated_by(&gate),
            1,
        );
        rig.server.reply_always(
            CHANNELS_PATH,
            resolved_channel("UCresolved", "Resolved Channel", "@resolved"),
        );
        let slow = tokio::spawn({
            let manager = Arc::clone(&rig.manager);
            async move { manager.resolve_identity().await }
        });
        gate.arrival().await;
        rig.manager.resolve_identity().await.unwrap();
        gate.open();

        let slow_result = slow.await.unwrap().unwrap();

        assert_eq!(
            (
                identity_of(&slow_result),
                identity_of(&stored_creds(&rig.repo).unwrap())
            ),
            (resolved_identity(), resolved_identity())
        );
    }

    #[tokio::test]
    async fn a_quota_refused_resolve_returns_quota_exhausted() {
        let rig = rig(&pending()).await;
        rig.server.reply_always(CHANNELS_PATH, quota_refusal());

        let outcome = rig.manager.resolve_identity().await;

        assert!(
            matches!(outcome, Err(PlatformError::QuotaExhausted)),
            "{:?}",
            outcome.err()
        );
    }

    #[tokio::test]
    async fn a_quota_refused_resolve_leaves_the_stored_identity_pending() {
        let rig = rig(&pending()).await;
        rig.server.reply_always(CHANNELS_PATH, quota_refusal());

        rig.manager.resolve_identity().await.err().unwrap();

        let stored = stored_creds(&rig.repo).unwrap();
        assert_eq!(
            (stored.identity_pending(), stored.access_token.expose()),
            (true, EXISTING_ACCESS)
        );
    }

    #[tokio::test]
    async fn a_resolve_for_an_account_without_a_channel_reports_no_channel_found() {
        let rig = rig(&pending()).await;
        rig.server
            .reply_always(CHANNELS_PATH, StubReply::ok(&json!({ "items": [] })));

        let outcome = rig.manager.resolve_identity().await;

        assert!(
            matches!(&outcome, Err(PlatformError::Refused { reason }) if reason == crate::account::auth::NO_CHANNEL_FOUND),
            "{:?}",
            outcome.err()
        );
    }

    #[tokio::test]
    async fn the_broadcaster_of_a_pending_identity_under_quota_is_the_quota_error() {
        let rig = rig(&pending()).await;
        rig.server.reply_always(CHANNELS_PATH, quota_refusal());

        let outcome = rig.manager.broadcaster().await;

        assert!(
            matches!(outcome, Err(PlatformError::QuotaExhausted)),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn the_broadcaster_of_a_pending_identity_is_the_resolved_channel() {
        let rig = rig(&pending()).await;
        rig.server.reply_always(
            CHANNELS_PATH,
            resolved_channel("UCresolved", "Resolved Channel", "@resolved"),
        );

        let broadcaster = rig.manager.broadcaster().await.unwrap();

        assert_eq!(
            (
                broadcaster.channel_id.as_str(),
                broadcaster.channel_title.as_str()
            ),
            ("UCresolved", "Resolved Channel")
        );
    }

    #[tokio::test]
    async fn the_handle_backfill_skips_the_lookup_while_the_identity_is_pending() {
        let rig = rig(&pending()).await;
        rig.server.reply_always(
            CHANNELS_PATH,
            resolved_channel("UCresolved", "Resolved Channel", "@resolved"),
        );

        let creds = rig.manager.ensure_channel_handle().await.unwrap();

        assert_eq!(
            (
                creds.identity_pending(),
                rig.server.request_count(CHANNELS_PATH)
            ),
            (true, 0)
        );
    }

    #[tokio::test]
    async fn the_handle_backfill_skips_the_lookup_when_the_handle_is_known() {
        let mut creds = fresh();
        creds.channel_handle = Some("@known".to_owned());
        let rig = rig(&creds).await;

        rig.manager.ensure_channel_handle().await.unwrap();

        assert_eq!(
            (
                rig.server.request_count(CHANNELS_PATH),
                used_today(&rig.quota).await
            ),
            (0, 0)
        );
    }

    mod revoke_grants {
        use wiremock::matchers::{body_string_contains, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        use super::*;

        async fn revoking_with(status: u16, server: &MockServer) {
            Mock::given(method("POST"))
                .and(path("/revoke"))
                .respond_with(ResponseTemplate::new(status).set_body_string(format!(
                    "upstream echoed {EXISTING_ACCESS} and {EXISTING_REFRESH}"
                )))
                .mount(server)
                .await;
        }

        fn manager_over(
            repo: Arc<MemoryCredentials>,
            server: &MockServer,
        ) -> YouTubeCredentialsManager {
            YouTubeCredentialsManager::new(
                repo,
                oauth_client_at(&server.uri()),
                unreachable_data_api(),
            )
        }

        #[tokio::test]
        async fn posts_the_refresh_token_and_keeps_the_stored_row() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/revoke"))
                .and(body_string_contains(format!(
                    "token={}",
                    EXISTING_REFRESH.replace('/', "%2F")
                )))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount(&server)
                .await;
            let repo = repo_with_creds(&fresh());
            let row_before = repo.stored(YOUTUBE_CREDENTIAL_ID);

            manager_over(repo.clone(), &server)
                .revoke_grants()
                .await
                .unwrap();

            assert_eq!(repo.stored(YOUTUBE_CREDENTIAL_ID), row_before);
            server.verify().await;
        }

        #[tokio::test]
        async fn treats_bad_request_as_an_already_dead_grant() {
            let server = MockServer::start().await;
            revoking_with(400, &server).await;

            let outcome = manager_over(repo_with_creds(&fresh()), &server)
                .revoke_grants()
                .await;

            assert!(outcome.is_ok(), "{outcome:?}");
            assert_eq!(server.received_requests().await.unwrap().len(), 1);
        }

        #[tokio::test]
        async fn a_server_error_fails_without_carrying_token_text_in_its_display() {
            let server = MockServer::start().await;
            revoking_with(503, &server).await;

            let error = manager_over(repo_with_creds(&fresh()), &server)
                .revoke_grants()
                .await
                .unwrap_err();

            let shown = error.to_string();
            assert!(
                matches!(error, PlatformError::Http { status: 503, .. }),
                "{shown}"
            );
            for token in [EXISTING_ACCESS, EXISTING_REFRESH] {
                assert!(!shown.contains(token), "{token} leaked into {shown}");
            }
        }

        #[tokio::test]
        async fn without_a_stored_credential_it_succeeds_and_sends_nothing() {
            let server = MockServer::start().await;
            let repo = Arc::new(MemoryCredentials::default());

            let outcome = manager_over(repo.clone(), &server).revoke_grants().await;

            assert!(outcome.is_ok(), "{outcome:?}");
            assert!(server.received_requests().await.unwrap().is_empty());
            assert_eq!(repo.stored(YOUTUBE_CREDENTIAL_ID), None);
        }

        #[test]
        fn a_failed_revoke_logs_no_token_text() {
            let (_, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async {
                    let server = MockServer::start().await;
                    revoking_with(503, &server).await;
                    manager_over(repo_with_creds(&fresh()), &server)
                        .revoke_grants()
                        .await
                        .unwrap_err();
                });

            let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
            assert!(!forge_lines.is_empty(), "the revoke must have logged");
            for token in [EXISTING_ACCESS, EXISTING_REFRESH] {
                assert!(
                    forge_lines.iter().all(|line| !line.mentions(token)),
                    "{token} reached a log line"
                );
            }
        }
    }
}
