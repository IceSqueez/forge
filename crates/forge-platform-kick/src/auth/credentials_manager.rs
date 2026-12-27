use std::sync::Arc;
use std::time::SystemTime;

use async_trait::async_trait;
use forge_net::Gateway;
use forge_platform_core::{
    CredentialState, CredentialStateTracker, PlatformError, SingleFlightRefresh, TokenRotation,
    credential_storage_error, expires_within_refresh_buffer, reauth_required,
};
use forge_storage::{CredentialId, CredentialsRepo};
use tokio::sync::watch;

use crate::auth::credentials::{KICK_CREDENTIAL_ID, KickCredentials};
use crate::auth::oauth_client::KickOAuthClient;
use crate::auth::{KickAuthBundle, expiry_after};

const PLATFORM: &str = crate::vocabulary::INTEGRATION_ID;

pub struct KickCredentialsManager {
    refresh: SingleFlightRefresh<KickRotation>,
    api: Gateway,
}

struct KickRotation {
    store: CredentialStore,
    oauth: KickOAuthClient,
}

impl KickCredentialsManager {
    pub fn new(repo: Arc<dyn CredentialsRepo>, oauth: KickOAuthClient, api: Gateway) -> Self {
        Self {
            refresh: SingleFlightRefresh::new(KickRotation {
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

    pub(crate) fn oauth_client(&self) -> &KickOAuthClient {
        &self.refresh.rotation().oauth
    }

    pub(crate) fn api(&self) -> &Gateway {
        &self.api
    }

    pub async fn load(&self) -> Result<Option<KickCredentials>, PlatformError> {
        self.store().load().await
    }

    pub async fn save_from_bundle(&self, bundle: KickAuthBundle) -> Result<(), PlatformError> {
        let creds = KickCredentials {
            access_token: bundle.access_token,
            refresh_token: bundle.refresh_token,
            user_id: bundle.user_id,
            username: bundle.username,
            client_id: bundle.client_id,
            expires_at: bundle.expires_at,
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

    pub async fn user_id(&self) -> Result<u64, PlatformError> {
        Ok(self.store().require().await?.user_id)
    }

    pub async fn refresh(
        &self,
        failed_access_token: &str,
    ) -> Result<KickCredentials, PlatformError> {
        self.refresh.replace_rejected(failed_access_token).await
    }

    pub async fn revoke_grants(&self) -> Result<(), PlatformError> {
        let _guard = self.refresh.exclusive().await;
        let Some(stored) = self.store().load().await? else {
            return Ok(());
        };
        let oauth = self.oauth_client();
        let access = oauth
            .revoke_access_until_dead(stored.access_token.expose())
            .await;
        let refresh = oauth
            .revoke_refresh_until_dead(stored.refresh_token.expose())
            .await;
        let outcome = access.and(refresh);
        match &outcome {
            Ok(()) => tracing::info!("kick grants revoked"),
            Err(PlatformError::Http { status, .. }) => {
                tracing::warn!(status = *status, "kick grant revoke failed");
            }
            Err(error) => tracing::warn!(error = %error, "kick grant revoke failed"),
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
impl TokenRotation for KickRotation {
    type Credential = KickCredentials;

    fn platform(&self) -> &'static str {
        PLATFORM
    }

    async fn load(&self) -> Result<Option<KickCredentials>, PlatformError> {
        self.store.load().await
    }

    fn access_token<'a>(&self, credential: &'a KickCredentials) -> &'a str {
        credential.access_token.expose()
    }

    fn near_expiry(&self, credential: &KickCredentials) -> bool {
        expires_within_refresh_buffer(credential.expires_at)
    }

    async fn rotate(&self, existing: KickCredentials) -> Result<KickCredentials, PlatformError> {
        let grant = self.oauth.refresh(existing.refresh_token.expose()).await?;
        let updated = KickCredentials {
            access_token: grant.access_token,
            refresh_token: grant.refresh_token.unwrap_or(existing.refresh_token),
            user_id: existing.user_id,
            username: existing.username,
            client_id: existing.client_id,
            expires_at: expiry_after(grant.expires_in)?,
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
    async fn load(&self) -> Result<Option<KickCredentials>, PlatformError> {
        let Some(json) = self
            .repo
            .load(&CredentialId::new(KICK_CREDENTIAL_ID))
            .await
            .map_err(|e| credential_storage_error(PLATFORM, e.stored_secret_unrecoverable(), e))?
        else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_str(&json)?))
    }

    async fn require(&self) -> Result<KickCredentials, PlatformError> {
        self.load().await?.ok_or_else(|| reauth_required(PLATFORM))
    }

    async fn persist(&self, creds: &KickCredentials) -> Result<(), PlatformError> {
        let json = serde_json::to_string(creds)?;
        self.repo
            .store(&CredentialId::new(KICK_CREDENTIAL_ID), &json)
            .await
            .map_err(|e| credential_storage_error(PLATFORM, e.stored_secret_unrecoverable(), e))?;
        self.expiry_tx
            .send_replace(Some(SystemTime::from(creds.expires_at)));
        Ok(())
    }

    async fn clear(&self) -> Result<(), PlatformError> {
        self.repo
            .delete(&CredentialId::new(KICK_CREDENTIAL_ID))
            .await
            .map_err(|e| credential_storage_error(PLATFORM, e.stored_secret_unrecoverable(), e))?;
        self.expiry_tx.send_replace(None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use forge_types::OAuthToken;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::SystemTime;

    use async_trait::async_trait;
    use forge_platform_core::PlatformError;
    use forge_storage::{CredentialId, CredentialsRepo, StorageError};
    use serde_json::json;
    use time::{Duration, OffsetDateTime};
    use tokio::sync::Notify;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::KickCredentialsManager;
    use crate::auth::KickAuthBundle;
    use crate::auth::credentials::{KICK_CREDENTIAL_ID, KickCredentials};
    use crate::test_support::{oauth_client_at, offline_manager, unreachable_api};

    const TOKEN_PATH: &str = "/token";
    const EXISTING_ACCESS: &str = "kick_access_existing";
    const EXISTING_REFRESH: &str = "kick_refresh_existing";
    const REFRESHED_ACCESS: &str = "kick_access_refreshed";
    const ROTATED_REFRESH: &str = "kick_refresh_rotated";
    const BUNDLE_ACCESS: &str = "kick_access_from_new_sign_in";

    #[derive(Default)]
    struct FirstStoreGate {
        armed: AtomicBool,
        arrived: Notify,
        release: Notify,
    }

    impl FirstStoreGate {
        fn armed() -> Arc<Self> {
            let gate = Self::default();
            gate.armed.store(true, Ordering::SeqCst);
            Arc::new(gate)
        }

        async fn arrival(&self) {
            self.arrived.notified().await;
        }

        fn open(&self) {
            self.release.notify_one();
        }

        async fn pass(&self) {
            if self.armed.swap(false, Ordering::SeqCst) {
                self.arrived.notify_one();
                self.release.notified().await;
            }
        }
    }

    #[derive(Default)]
    struct InMemRepo {
        rows: Mutex<HashMap<String, String>>,
        gate: Option<Arc<FirstStoreGate>>,
    }

    impl InMemRepo {
        fn holding(creds: &KickCredentials, gate: Option<Arc<FirstStoreGate>>) -> Arc<Self> {
            let repo = Self {
                rows: Mutex::default(),
                gate,
            };
            repo.rows.lock().unwrap().insert(
                KICK_CREDENTIAL_ID.to_owned(),
                serde_json::to_string(creds).unwrap(),
            );
            Arc::new(repo)
        }

        fn stored(&self) -> Option<KickCredentials> {
            self.rows
                .lock()
                .unwrap()
                .get(KICK_CREDENTIAL_ID)
                .and_then(|s| serde_json::from_str(s).ok())
        }
    }

    #[async_trait]
    impl CredentialsRepo for InMemRepo {
        async fn store(&self, id: &CredentialId, plaintext: &str) -> Result<(), StorageError> {
            if let Some(gate) = &self.gate {
                gate.pass().await;
            }
            self.rows
                .lock()
                .unwrap()
                .insert(id.as_str().to_owned(), plaintext.to_owned());
            Ok(())
        }

        async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
            Ok(self.rows.lock().unwrap().get(id.as_str()).cloned())
        }

        async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
            Ok(self.rows.lock().unwrap().remove(id.as_str()).is_some())
        }

        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            Ok(self
                .rows
                .lock()
                .unwrap()
                .keys()
                .map(|k| CredentialId::new(k.clone()))
                .collect())
        }

        async fn last_refresh(
            &self,
            _id: &CredentialId,
        ) -> Result<Option<OffsetDateTime>, StorageError> {
            Ok(None)
        }

        async fn mark_refreshed(&self, _id: &CredentialId) -> Result<(), StorageError> {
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

    fn stub_creds(expires_at: OffsetDateTime) -> KickCredentials {
        KickCredentials {
            access_token: OAuthToken::new(EXISTING_ACCESS),
            refresh_token: OAuthToken::new(EXISTING_REFRESH),
            user_id: 42,
            username: "streamer".to_owned(),
            client_id: "test_cid".to_owned(),
            expires_at,
        }
    }

    fn fresh() -> KickCredentials {
        stub_creds(OffsetDateTime::now_utc() + Duration::hours(1))
    }

    fn near_expiry() -> KickCredentials {
        stub_creds(OffsetDateTime::now_utc() + Duration::seconds(60))
    }

    fn refreshed_grant(access: &str) -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(json!({
            "access_token": access,
            "refresh_token": ROTATED_REFRESH,
            "expires_in": 86400
        }))
    }

    fn bundle() -> KickAuthBundle {
        KickAuthBundle {
            access_token: OAuthToken::new(BUNDLE_ACCESS),
            refresh_token: OAuthToken::new("kick_refresh_from_new_sign_in"),
            user_id: 99,
            username: "bundle_streamer".to_owned(),
            client_id: "bundle_cid".to_owned(),
            expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
        }
    }

    struct Rig {
        server: MockServer,
        repo: Arc<InMemRepo>,
        manager: Arc<KickCredentialsManager>,
    }

    impl Rig {
        async fn token_posts(&self) -> usize {
            self.server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .filter(|request| request.url.path() == TOKEN_PATH)
                .count()
        }

        async fn answer_always(&self, reply: ResponseTemplate) {
            Mock::given(method("POST"))
                .and(path(TOKEN_PATH))
                .respond_with(reply)
                .mount(&self.server)
                .await;
        }
    }

    async fn rig_gated(creds: &KickCredentials, gate: Option<Arc<FirstStoreGate>>) -> Rig {
        let server = MockServer::start().await;
        let repo = InMemRepo::holding(creds, gate);
        let manager = Arc::new(KickCredentialsManager::new(
            repo.clone(),
            oauth_client_at(&server.uri()),
            unreachable_api(),
        ));
        Rig {
            server,
            repo,
            manager,
        }
    }

    async fn rig(creds: &KickCredentials) -> Rig {
        rig_gated(creds, None).await
    }

    mod expiry_watch {
        use super::*;

        #[tokio::test]
        async fn publishes_persisted_expiry_on_save() {
            let repo = Arc::new(InMemRepo::default());
            let manager = offline_manager(repo.clone());
            let expiry = manager.subscribe_expiry();
            let initial = *expiry.borrow();

            manager.save_from_bundle(bundle()).await.unwrap();

            let persisted = repo.stored().unwrap().expires_at;
            assert_eq!(
                (initial, *expiry.borrow()),
                (None, Some(SystemTime::from(persisted)))
            );
        }

        #[tokio::test]
        async fn clears_on_clear() {
            let manager = offline_manager(Arc::new(InMemRepo::default()));
            let expiry = manager.subscribe_expiry();
            manager.save_from_bundle(bundle()).await.unwrap();

            manager.clear().await.unwrap();

            assert_eq!(*expiry.borrow(), None);
        }

        #[tokio::test]
        async fn publishes_refreshed_expiry() {
            let rig = rig(&near_expiry()).await;
            rig.answer_always(refreshed_grant(REFRESHED_ACCESS)).await;
            let expiry = rig.manager.subscribe_expiry();

            rig.manager.get_valid_access_token().await.unwrap();

            let persisted = rig.repo.stored().unwrap().expires_at;
            assert_eq!(*expiry.borrow(), Some(SystemTime::from(persisted)));
        }
    }

    mod load {
        use super::*;

        #[tokio::test]
        async fn returns_none_without_row() {
            let manager = offline_manager(Arc::new(InMemRepo::default()));

            assert!(manager.load().await.unwrap().is_none());
        }

        #[tokio::test]
        async fn asks_for_reauth_when_stored_secret_cannot_be_decrypted() {
            let manager = offline_manager(Arc::new(LoadFailsRepo(|| StorageError::Decryption)));

            let error = manager.load().await.unwrap_err();

            assert!(
                matches!(&error, PlatformError::ReauthRequired { platform } if platform == "kick"),
                "{error:?}"
            );
        }

        #[tokio::test]
        async fn keeps_locked_store_retryable_as_storage_error() {
            let manager = offline_manager(Arc::new(LoadFailsRepo(|| StorageError::Connection {
                reason: "database is locked".to_owned(),
            })));

            let error = manager.load().await.unwrap_err();

            assert!(matches!(&error, PlatformError::Storage { .. }), "{error:?}");
        }
    }

    mod save_from_bundle {
        use super::*;

        #[tokio::test]
        async fn persists_credentials() {
            let repo = Arc::new(InMemRepo::default());
            let manager = offline_manager(repo.clone());

            manager.save_from_bundle(bundle()).await.unwrap();

            let stored = repo.stored().unwrap();
            assert_eq!(
                (
                    stored.access_token.expose(),
                    stored.refresh_token.expose(),
                    stored.user_id,
                    stored.username.as_str(),
                    stored.client_id.as_str()
                ),
                (
                    BUNDLE_ACCESS,
                    "kick_refresh_from_new_sign_in",
                    99,
                    "bundle_streamer",
                    "bundle_cid"
                )
            );
        }
    }

    mod access_token {
        use super::*;

        #[tokio::test]
        async fn returns_existing_without_request_when_fresh() {
            let rig = rig(&fresh()).await;

            let token = rig.manager.get_valid_access_token().await.unwrap();

            assert_eq!(
                (token.as_str(), rig.token_posts().await),
                (EXISTING_ACCESS, 0)
            );
        }

        #[tokio::test]
        async fn refreshes_then_persists_when_near_expiry() {
            let rig = rig(&near_expiry()).await;
            rig.answer_always(refreshed_grant(REFRESHED_ACCESS)).await;

            let token = rig.manager.get_valid_access_token().await.unwrap();

            let stored = rig.repo.stored().unwrap();
            assert_eq!(
                (
                    token.as_str(),
                    stored.access_token.expose(),
                    stored.refresh_token.expose(),
                    stored.user_id,
                    stored.expires_at > OffsetDateTime::now_utc() + Duration::hours(23)
                ),
                (
                    REFRESHED_ACCESS,
                    REFRESHED_ACCESS,
                    ROTATED_REFRESH,
                    42,
                    true
                )
            );
        }

        #[tokio::test]
        async fn asks_for_reauth_without_credentials() {
            let manager = offline_manager(Arc::new(InMemRepo::default()));

            let err = manager.get_valid_access_token().await.unwrap_err();

            assert!(
                matches!(err, PlatformError::ReauthRequired { .. }),
                "{err:?}"
            );
        }
    }

    mod failed_refresh {
        use super::*;
        use rstest::rstest;

        fn refused_grant() -> ResponseTemplate {
            ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST.as_u16())
                .set_body_json(json!({ "error": "Invalid request" }))
        }

        fn overflowing_lifetime() -> ResponseTemplate {
            ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(json!({
                "access_token": REFRESHED_ACCESS,
                "refresh_token": ROTATED_REFRESH,
                "expires_in": u64::MAX
            }))
        }

        async fn near_expiry_rig_answering(reply: ResponseTemplate) -> Rig {
            let rig = rig(&near_expiry()).await;
            rig.answer_always(reply).await;
            rig
        }

        #[tokio::test]
        async fn asks_for_reauth_when_grant_is_refused() {
            let rig = near_expiry_rig_answering(refused_grant()).await;

            let outcome = rig.manager.get_valid_access_token().await;

            assert!(
                matches!(outcome, Err(PlatformError::ReauthRequired { .. })),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn reports_malformed_when_lifetime_overflows() {
            let rig = near_expiry_rig_answering(overflowing_lifetime()).await;

            let outcome = rig.manager.get_valid_access_token().await;

            assert!(
                matches!(outcome, Err(PlatformError::MalformedResponse { .. })),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::refused_grant(refused_grant())]
        #[case::overflowing_lifetime(overflowing_lifetime())]
        #[tokio::test]
        async fn keeps_stored_credentials(#[case] reply: ResponseTemplate) {
            let rig = near_expiry_rig_answering(reply).await;

            let _refused = rig.manager.get_valid_access_token().await.unwrap_err();

            let stored = rig.repo.stored().unwrap();
            assert_eq!(
                (stored.access_token.expose(), stored.refresh_token.expose()),
                (EXISTING_ACCESS, EXISTING_REFRESH)
            );
        }
    }

    mod refresh {
        use super::*;

        #[tokio::test]
        async fn keeps_stored_refresh_token_when_grant_omits_it() {
            let rig = rig(&fresh()).await;
            rig.answer_always(
                ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(
                    json!({ "access_token": "kick_access_only", "expires_in": 86400 }),
                ),
            )
            .await;

            rig.manager.refresh(EXISTING_ACCESS).await.unwrap();

            let stored = rig.repo.stored().unwrap();
            assert_eq!(
                (stored.access_token.expose(), stored.refresh_token.expose()),
                ("kick_access_only", EXISTING_REFRESH)
            );
        }
    }

    mod exclusive_access {
        use super::*;

        #[test]
        fn clear_waits_for_refresh_in_flight() {
            forge_test_support::run_with_quiescence(|quiet| async move {
                let gate = FirstStoreGate::armed();
                let rig = rig_gated(&near_expiry(), Some(Arc::clone(&gate))).await;
                rig.answer_always(refreshed_grant(REFRESHED_ACCESS)).await;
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
                let row_while_refresh_in_flight = rig.repo.stored().is_some();
                gate.open();

                refreshing.await.unwrap().unwrap();
                clearing.await.unwrap().unwrap();

                assert_eq!(
                    (row_while_refresh_in_flight, rig.repo.stored().is_none()),
                    (true, true)
                );
            });
        }

        #[test]
        fn refresh_never_overwrites_concurrent_sign_in() {
            forge_test_support::run_with_quiescence(|quiet| async move {
                let gate = FirstStoreGate::armed();
                let rig = rig_gated(&near_expiry(), Some(Arc::clone(&gate))).await;
                rig.answer_always(refreshed_grant(REFRESHED_ACCESS)).await;
                let refreshing = tokio::spawn({
                    let manager = Arc::clone(&rig.manager);
                    async move { manager.get_valid_access_token().await }
                });
                gate.arrival().await;
                let saving = tokio::spawn({
                    let manager = Arc::clone(&rig.manager);
                    async move { manager.save_from_bundle(bundle()).await }
                });
                quiet.reached().await;
                gate.open();

                refreshing.await.unwrap().unwrap();
                saving.await.unwrap().unwrap();

                assert_eq!(
                    rig.repo.stored().unwrap().access_token.expose(),
                    BUNDLE_ACCESS
                );
            });
        }
    }

    mod clear {
        use super::*;

        #[tokio::test]
        async fn removes_credentials_row() {
            let rig = rig(&fresh()).await;

            rig.manager.clear().await.unwrap();

            assert!(rig.repo.stored().is_none());
        }
    }

    mod revoke {
        use super::*;
        use rstest::rstest;

        const REVOKE_PATH: &str = "/revoke";

        #[derive(Debug, PartialEq)]
        struct RevokeCall {
            token: String,
            hint: String,
            body_empty: bool,
        }

        impl Rig {
            async fn answer_revoke(&self, hint: &str, reply: ResponseTemplate) {
                Mock::given(method("POST"))
                    .and(path(REVOKE_PATH))
                    .and(query_param("token_hint_type", hint))
                    .respond_with(reply)
                    .mount(&self.server)
                    .await;
            }

            async fn answer_revokes(&self, access: ResponseTemplate, refresh: ResponseTemplate) {
                self.answer_revoke("access_token", access).await;
                self.answer_revoke("refresh_token", refresh).await;
            }

            async fn revoke_calls(&self) -> Vec<RevokeCall> {
                self.server
                    .received_requests()
                    .await
                    .unwrap()
                    .iter()
                    .filter(|request| request.url.path() == REVOKE_PATH)
                    .map(|request| {
                        let query = |name: &str| {
                            request
                                .url
                                .query_pairs()
                                .find(|(key, _)| key == name)
                                .map(|(_, value)| value.into_owned())
                                .unwrap_or_default()
                        };
                        RevokeCall {
                            token: query("token"),
                            hint: query("token_hint_type"),
                            body_empty: request.body.is_empty(),
                        }
                    })
                    .collect()
            }
        }

        fn revoke_reply(status: reqwest::StatusCode) -> ResponseTemplate {
            ResponseTemplate::new(status.as_u16())
        }

        fn both_revoked() -> Vec<RevokeCall> {
            vec![
                RevokeCall {
                    token: EXISTING_ACCESS.to_owned(),
                    hint: "access_token".to_owned(),
                    body_empty: true,
                },
                RevokeCall {
                    token: EXISTING_REFRESH.to_owned(),
                    hint: "refresh_token".to_owned(),
                    body_empty: true,
                },
            ]
        }

        async fn revoke_answered(
            access: reqwest::StatusCode,
            refresh: reqwest::StatusCode,
        ) -> (Rig, Result<(), PlatformError>) {
            let rig = rig(&fresh()).await;
            rig.answer_revokes(revoke_reply(access), revoke_reply(refresh))
                .await;
            let outcome = rig.manager.revoke_grants().await;
            (rig, outcome)
        }

        fn refused_revoke(
            status: reqwest::StatusCode,
        ) -> (String, Vec<forge_test_support::log_capture::CapturedLine>) {
            crate::test_support::capture_blocking(tracing::Level::TRACE, async {
                let (_rig, outcome) = revoke_answered(status, status).await;
                outcome.expect_err("a refused revoke fails").to_string()
            })
        }

        #[tokio::test]
        async fn posts_access_then_refresh_in_query_without_body() {
            let (rig, outcome) =
                revoke_answered(reqwest::StatusCode::OK, reqwest::StatusCode::OK).await;

            assert_eq!(
                (outcome.is_ok(), rig.revoke_calls().await),
                (true, both_revoked())
            );
        }

        #[tokio::test]
        async fn treats_bad_request_as_dead_token() {
            let (rig, outcome) = revoke_answered(
                reqwest::StatusCode::BAD_REQUEST,
                reqwest::StatusCode::BAD_REQUEST,
            )
            .await;

            assert_eq!(
                (outcome.is_ok(), rig.revoke_calls().await),
                (true, both_revoked())
            );
        }

        #[tokio::test]
        async fn returns_access_error_after_access_failure() {
            let (_rig, outcome) = revoke_answered(
                reqwest::StatusCode::INTERNAL_SERVER_ERROR,
                reqwest::StatusCode::OK,
            )
            .await;

            assert!(
                matches!(
                    outcome,
                    Err(PlatformError::Http { status, .. })
                        if status == reqwest::StatusCode::INTERNAL_SERVER_ERROR.as_u16()
                ),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn still_revokes_refresh_after_access_failure() {
            let (rig, _outcome) = revoke_answered(
                reqwest::StatusCode::INTERNAL_SERVER_ERROR,
                reqwest::StatusCode::OK,
            )
            .await;

            assert_eq!(rig.revoke_calls().await, both_revoked());
        }

        #[tokio::test]
        async fn returns_rate_limited_when_refresh_revoke_is_throttled() {
            let rig = rig(&fresh()).await;
            rig.answer_revokes(
                revoke_reply(reqwest::StatusCode::OK),
                revoke_reply(reqwest::StatusCode::TOO_MANY_REQUESTS)
                    .insert_header("retry-after", "7"),
            )
            .await;

            let outcome = rig.manager.revoke_grants().await;

            assert!(
                matches!(
                    &outcome,
                    Err(PlatformError::RateLimited { retry_after }) if retry_after.as_secs() == 7
                ),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn succeeds_without_request_when_nothing_is_stored() {
            let server = MockServer::start().await;
            let manager = KickCredentialsManager::new(
                Arc::new(InMemRepo::default()),
                oauth_client_at(&server.uri()),
                unreachable_api(),
            );

            let outcome = manager.revoke_grants().await;

            assert_eq!(
                (
                    outcome.is_ok(),
                    server.received_requests().await.unwrap().len()
                ),
                (true, 0)
            );
        }

        #[tokio::test]
        async fn keeps_stored_credentials() {
            let (rig, outcome) =
                revoke_answered(reqwest::StatusCode::OK, reqwest::StatusCode::OK).await;
            outcome.unwrap();

            let stored = rig.repo.stored().map(|creds| {
                (
                    creds.access_token.expose().to_owned(),
                    creds.refresh_token.expose().to_owned(),
                )
            });
            assert_eq!(
                stored,
                Some((EXISTING_ACCESS.to_owned(), EXISTING_REFRESH.to_owned()))
            );
        }

        #[rstest]
        #[case::unauthorized(reqwest::StatusCode::UNAUTHORIZED)]
        #[case::throttled(reqwest::StatusCode::TOO_MANY_REQUESTS)]
        #[case::server_error(reqwest::StatusCode::INTERNAL_SERVER_ERROR)]
        fn keeps_tokens_out_of_error_text(#[case] status: reqwest::StatusCode) {
            let (shown, _lines) = refused_revoke(status);

            for token in [EXISTING_ACCESS, EXISTING_REFRESH] {
                assert!(!shown.contains(token), "error shows {token}");
            }
        }

        #[rstest]
        #[case::unauthorized(reqwest::StatusCode::UNAUTHORIZED)]
        #[case::throttled(reqwest::StatusCode::TOO_MANY_REQUESTS)]
        #[case::server_error(reqwest::StatusCode::INTERNAL_SERVER_ERROR)]
        fn keeps_tokens_out_of_logs(#[case] status: reqwest::StatusCode) {
            let (_shown, lines) = refused_revoke(status);

            assert!(
                lines
                    .iter()
                    .any(|line| line.message().contains("kick grant revoke failed")),
                "no line to audit"
            );
            for token in [EXISTING_ACCESS, EXISTING_REFRESH] {
                assert!(
                    lines.iter().all(|line| !line.mentions(token)),
                    "logs show {token}: {lines:?}"
                );
            }
        }
    }
}
