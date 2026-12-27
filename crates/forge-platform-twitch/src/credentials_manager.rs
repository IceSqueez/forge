use std::sync::{Arc, RwLock, Weak};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use forge_platform_core::{
    CredentialState, CredentialStateTracker, PlatformError, REFRESH_BUFFER, SingleFlightRefresh,
    TokenRotation, credential_storage_error, reauth_required,
};
use forge_storage::{CredentialId, CredentialsRepo, StorageError};
use forge_types::{OAuthToken, RecoverRwLock};
use tracing::{info, warn};

use crate::auth::TwitchAuthBundle;
use crate::credentials::{
    StoredCredential, TWITCH_BOT_CREDENTIAL_ID, TWITCH_CREDENTIAL_ID, load_at, store_at,
    store_credential_at,
};
use crate::oauth_client::TwitchOAuthClient;
use crate::vocabulary::PLATFORM_ID;

pub(crate) trait StoredLoginFollower: Send + Sync {
    fn stored_login_changed(self: Arc<Self>, login: Option<String>);
}

pub struct TwitchCredentialsManager {
    refresh: SingleFlightRefresh<TwitchRotation>,
    login_follower: RwLock<Option<Weak<dyn StoredLoginFollower>>>,
}

struct TwitchRotation {
    repo: Arc<dyn CredentialsRepo>,
    credential_id: &'static str,
    oauth: TwitchOAuthClient,
    expiry_tx: tokio::sync::watch::Sender<Option<SystemTime>>,
}

impl TwitchCredentialsManager {
    pub fn new(oauth: TwitchOAuthClient, repo: Arc<dyn CredentialsRepo>) -> Self {
        Self::bound_to(TWITCH_CREDENTIAL_ID, oauth, repo)
    }

    pub(crate) fn for_bot(oauth: TwitchOAuthClient, repo: Arc<dyn CredentialsRepo>) -> Self {
        Self::bound_to(TWITCH_BOT_CREDENTIAL_ID, oauth, repo)
    }

    fn bound_to(
        credential_id: &'static str,
        oauth: TwitchOAuthClient,
        repo: Arc<dyn CredentialsRepo>,
    ) -> Self {
        Self {
            refresh: SingleFlightRefresh::new(TwitchRotation {
                repo,
                credential_id,
                oauth,
                expiry_tx: tokio::sync::watch::channel(None).0,
            }),
            login_follower: RwLock::new(None),
        }
    }

    pub(crate) fn report_stored_login_to(&self, follower: Weak<dyn StoredLoginFollower>) {
        *self.login_follower.write_recover() = Some(follower);
    }

    fn report_stored_login(&self, login: Option<String>) {
        let follower = self
            .login_follower
            .read_recover()
            .as_ref()
            .and_then(Weak::upgrade);
        if let Some(follower) = follower {
            follower.stored_login_changed(login);
        }
    }

    pub(crate) fn subscribe_expiry(&self) -> tokio::sync::watch::Receiver<Option<SystemTime>> {
        self.refresh.rotation().expiry_tx.subscribe()
    }

    pub(crate) fn credential_state(&self) -> &CredentialStateTracker {
        self.refresh.credential_state()
    }

    pub async fn load(&self) -> Result<Option<StoredCredential>, PlatformError> {
        self.refresh.rotation().load().await
    }

    pub async fn get_valid_access_token(&self) -> Result<OAuthToken, PlatformError> {
        self.refresh
            .valid_credential()
            .await
            .map(|credential| credential.access_token)
    }

    pub async fn refresh(
        &self,
        failed_access_token: &OAuthToken,
    ) -> Result<StoredCredential, PlatformError> {
        self.refresh
            .replace_rejected(failed_access_token.expose())
            .await
    }

    pub(crate) async fn adopt(&self, auth: &TwitchAuthBundle) -> Result<(), StorageError> {
        let _guard = self.refresh.exclusive().await;
        let rotation = self.refresh.rotation();
        store_at(rotation.repo.as_ref(), rotation.credential_id, auth).await?;
        self.report_stored_login(Some(auth.user_info.login.clone()));
        Ok(())
    }

    pub async fn clear(&self) -> Result<(), PlatformError> {
        let _guard = self.refresh.exclusive().await;
        self.forget_stored().await
    }

    pub(crate) async fn revoke_and_clear<F, Fut>(&self, revoke: F) -> Result<(), PlatformError>
    where
        F: FnOnce(StoredCredential) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let _guard = self.refresh.exclusive().await;
        if let Some(stored) = self.load().await? {
            revoke(stored).await;
        }
        self.forget_stored().await
    }

    pub async fn revoke_grants(&self) -> Result<(), PlatformError> {
        let _guard = self.refresh.exclusive().await;
        let Some(stored) = self.load().await? else {
            return Ok(());
        };
        let oauth = &self.refresh.rotation().oauth;
        let access = oauth.revoke_until_dead(&stored.access_token).await;
        let refresh = match &stored.refresh_token {
            Some(token) => oauth.revoke_until_dead(token).await,
            None => Ok(()),
        };
        let outcome = access.and(refresh);
        match &outcome {
            Ok(()) => info!("twitch grants revoked"),
            Err(PlatformError::Http { status, .. }) => {
                warn!(status = *status, "twitch grant revoke failed");
            }
            Err(error) => warn!(error = %error, "twitch grant revoke failed"),
        }
        outcome
    }

    async fn forget_stored(&self) -> Result<(), PlatformError> {
        self.refresh.rotation().delete_stored().await?;
        self.credential_state().report(CredentialState::Valid);
        self.report_stored_login(None);
        Ok(())
    }
}

impl TwitchRotation {
    async fn delete_stored(&self) -> Result<(), PlatformError> {
        self.repo
            .delete(&CredentialId::new(self.credential_id))
            .await
            .map_err(|e| {
                credential_storage_error(PLATFORM_ID, e.stored_secret_unrecoverable(), e)
            })?;
        self.expiry_tx.send_replace(None);
        Ok(())
    }
}

#[async_trait]
impl TokenRotation for TwitchRotation {
    type Credential = StoredCredential;

    fn platform(&self) -> &'static str {
        PLATFORM_ID
    }

    async fn load(&self) -> Result<Option<StoredCredential>, PlatformError> {
        load_at(self.repo.as_ref(), self.credential_id)
            .await
            .map_err(|e| credential_storage_error(PLATFORM_ID, e.stored_secret_unrecoverable(), e))
    }

    fn access_token<'a>(&self, credential: &'a StoredCredential) -> &'a str {
        credential.access_token.expose()
    }

    fn near_expiry(&self, credential: &StoredCredential) -> bool {
        credential
            .expires_at
            .map(|at| at <= SystemTime::now() + REFRESH_BUFFER)
            .unwrap_or(false)
    }

    async fn rotate(&self, existing: StoredCredential) -> Result<StoredCredential, PlatformError> {
        let refresh_token = existing
            .refresh_token
            .clone()
            .ok_or_else(|| reauth_required(PLATFORM_ID))?;
        let renewed = rotate_credential(
            &self.oauth,
            self.repo.as_ref(),
            self.credential_id,
            &refresh_token,
            existing,
        )
        .await?;
        self.expiry_tx.send_replace(renewed.expires_at);
        Ok(renewed)
    }

    fn task_lost(&self, detail: String) -> PlatformError {
        PlatformError::Network {
            reason: format!("token refresh task ended: {detail}"),
        }
    }
}

macro_rules! warn_token_failure {
    ($context:literal, $error:expr) => {
        match $error {
            forge_platform_core::PlatformError::Http { status, .. } => {
                tracing::warn!(status = *status, $context);
            }
            other => tracing::warn!(error = %other, $context),
        }
    };
}
pub(crate) use warn_token_failure;

async fn rotate_credential(
    oauth: &TwitchOAuthClient,
    repo: &dyn CredentialsRepo,
    credential_id: &'static str,
    refresh_token: &OAuthToken,
    existing: StoredCredential,
) -> Result<StoredCredential, PlatformError> {
    let parsed = match oauth.refresh(refresh_token).await {
        Ok(parsed) => parsed,
        Err(e) => {
            if matches!(e, PlatformError::ReauthRequired { .. }) {
                warn!("twitch token refresh rejected; re-authorization required");
            } else {
                warn_token_failure!("twitch token refresh failed", &e);
            }
            return Err(e);
        }
    };
    info!(
        expires_in_secs = ?parsed.expires_in,
        rotated_refresh_token = parsed.refresh_token.is_some(),
        "twitch access token refreshed"
    );

    let renewed = StoredCredential {
        access_token: parsed.access_token,
        refresh_token: Some(
            parsed
                .refresh_token
                .unwrap_or_else(|| refresh_token.clone()),
        ),
        user_id: existing.user_id,
        login: existing.login,
        expires_at: parsed
            .expires_in
            .filter(|secs| *secs > 0)
            .and_then(|secs| SystemTime::now().checked_add(Duration::from_secs(secs))),
    };
    store_credential_at(repo, credential_id, &renewed)
        .await
        .map_err(|e| credential_storage_error(PLATFORM_ID, e.stored_secret_unrecoverable(), e))?;
    Ok(renewed)
}

#[async_trait]
impl crate::helix::HelixTokenSource for TwitchCredentialsManager {
    async fn access_token(&self) -> Result<OAuthToken, crate::error::TwitchError> {
        self.get_valid_access_token()
            .await
            .map_err(token_error_to_helix)
    }
}

fn token_error_to_helix(e: PlatformError) -> crate::error::TwitchError {
    match e {
        PlatformError::ReauthRequired { .. } => crate::error::TwitchError::ReauthRequired,
        PlatformError::Storage { reason } => crate::error::TwitchError::Credentials(reason),
        PlatformError::Http { status, .. } => crate::error::TwitchError::Credentials(format!(
            "twitch token refresh failed: HTTP {status}"
        )),
        PlatformError::Network { reason } => {
            crate::error::TwitchError::Credentials(format!("twitch token refresh failed: {reason}"))
        }
        _ => crate::error::TwitchError::Credentials("twitch token refresh failed".to_owned()),
    }
}

#[async_trait]
impl crate::helix::HelixTokenRefresher for TwitchCredentialsManager {
    async fn refresh(
        &self,
        failed_token: &OAuthToken,
    ) -> Result<OAuthToken, crate::error::TwitchError> {
        self.refresh(failed_token)
            .await
            .map(|renewed| renewed.access_token)
            .map_err(token_error_to_helix)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use forge_storage::test_support::MemoryCredentials;

    use std::sync::Arc;

    use std::time::SystemTime;

    use async_trait::async_trait;
    use forge_platform_core::PlatformError;
    use forge_storage::{CredentialId, CredentialsRepo, StorageError};
    use forge_types::OAuthToken;
    use serde_json::json;
    use time::OffsetDateTime;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::TwitchCredentialsManager;
    use crate::credentials::{StoredCredential, TWITCH_CREDENTIAL_ID};

    pub(crate) fn seeded_repo(cred: &StoredCredential) -> Arc<MemoryCredentials> {
        let expires_at_unix: Option<i64> = cred.expires_at.and_then(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_secs() as i64)
        });
        let blob = json!({
            "access_token": cred.access_token.expose(),
            "refresh_token": cred.refresh_token.as_ref().map(OAuthToken::expose),
            "user_id": cred.user_id,
            "login": cred.login,
            "expires_at_unix": expires_at_unix,
        })
        .to_string();
        Arc::new(MemoryCredentials::holding(TWITCH_CREDENTIAL_ID, &blob))
    }

    fn stored_cred(repo: &MemoryCredentials) -> Option<StoredCredential> {
        let json = repo.stored(TWITCH_CREDENTIAL_ID)?;
        let v: serde_json::Value = serde_json::from_str(&json).ok()?;
        let access_token = OAuthToken::new(v["access_token"].as_str()?.to_owned());
        let refresh_token = v["refresh_token"]
            .as_str()
            .map(|s| OAuthToken::new(s.to_owned()));
        Some(StoredCredential {
            access_token,
            refresh_token,
            user_id: v["user_id"].as_str().unwrap_or("").to_owned(),
            login: v["login"].as_str().unwrap_or("").to_owned(),
            expires_at: None,
        })
    }

    pub(crate) fn stub_cred(expires_at: SystemTime) -> StoredCredential {
        StoredCredential {
            access_token: OAuthToken::new("existing_access"),
            refresh_token: Some(OAuthToken::new("existing_refresh")),
            user_id: "user_1".to_owned(),
            login: "streamer".to_owned(),
            expires_at: Some(expires_at),
        }
    }

    fn manager_with_server(
        repo: Arc<dyn CredentialsRepo>,
        server: &MockServer,
    ) -> TwitchCredentialsManager {
        TwitchCredentialsManager::new(
            crate::test_support::oauth_client_at(&server.uri(), "test_client_id"),
            repo,
        )
    }

    const BODY_SENTINEL: &str = "REFRESH_BODY_SENTINEL_p3k";
    const ISSUED_TTL_SECS: u64 = 14400;

    fn in_secs(secs: u64) -> SystemTime {
        SystemTime::now() + std::time::Duration::from_secs(secs)
    }

    fn near_expiry() -> SystemTime {
        in_secs(10)
    }

    fn far_expiry() -> SystemTime {
        in_secs(3600)
    }

    fn rotating_token_endpoint() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(json!({
            "access_token": "new_access",
            "refresh_token": "rotated_refresh",
            "expires_in": ISSUED_TTL_SECS,
        }))
    }

    async fn mount_token_endpoint(server: &MockServer, response: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(response)
            .mount(server)
            .await;
    }

    async fn token_posts(server: &MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.url.path() == "/token")
            .count()
    }

    async fn refreshed_manager(
        response: ResponseTemplate,
    ) -> (MockServer, TwitchCredentialsManager) {
        let server = MockServer::start().await;
        mount_token_endpoint(&server, response).await;
        let mgr = manager_with_server(seeded_repo(&stub_cred(near_expiry())), &server);
        (server, mgr)
    }

    fn failing_refresh(
        status: u16,
    ) -> (
        PlatformError,
        Vec<forge_test_support::log_capture::CapturedLine>,
    ) {
        forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async move {
            let (_server, mgr) =
                refreshed_manager(ResponseTemplate::new(status).set_body_json(json!({
                    "error": "invalid_grant",
                    "error_description": BODY_SENTINEL,
                })))
                .await;
            mgr.refresh(&OAuthToken::new("existing_access"))
                .await
                .unwrap_err()
        })
    }

    type ManagerFor = fn(
        crate::oauth_client::TwitchOAuthClient,
        Arc<dyn CredentialsRepo>,
    ) -> TwitchCredentialsManager;

    struct StoreFailsRepo(Arc<MemoryCredentials>);

    #[async_trait]
    impl CredentialsRepo for StoreFailsRepo {
        async fn store(&self, _: &CredentialId, _: &str) -> Result<(), StorageError> {
            Err(StorageError::Decryption)
        }

        async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
            self.0.load(id).await
        }

        async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
            self.0.delete(id).await
        }

        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            self.0.list_ids().await
        }

        async fn last_refresh(
            &self,
            id: &CredentialId,
        ) -> Result<Option<OffsetDateTime>, StorageError> {
            self.0.last_refresh(id).await
        }

        async fn mark_refreshed(&self, id: &CredentialId) -> Result<(), StorageError> {
            self.0.mark_refreshed(id).await
        }
    }

    mod get_valid_access_token {
        use super::*;

        #[tokio::test]
        async fn returns_stored_token_without_refresh_when_far_from_expiry() {
            let server = MockServer::start().await;
            let mgr = manager_with_server(seeded_repo(&stub_cred(far_expiry())), &server);

            let token = mgr.get_valid_access_token().await.unwrap();

            assert_eq!(
                (
                    token.expose(),
                    server.received_requests().await.unwrap().len()
                ),
                ("existing_access", 0)
            );
        }

        #[tokio::test]
        async fn requires_reauth_without_network_call_when_no_credential_stored() {
            let server = MockServer::start().await;
            let mgr = manager_with_server(Arc::new(MemoryCredentials::default()), &server);

            let err = mgr.get_valid_access_token().await.unwrap_err();

            assert_eq!(
                (
                    matches!(err, PlatformError::ReauthRequired { .. }),
                    server.received_requests().await.unwrap().len()
                ),
                (true, 0)
            );
        }
    }

    mod refresh {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::rotated_by_upstream(Some("rotated_refresh"), "rotated_refresh")]
        #[case::omitted_by_upstream(None, "existing_refresh")]
        #[tokio::test]
        async fn stores_refresh_token(#[case] issued: Option<&str>, #[case] expected: &str) {
            let mut body = json!({ "access_token": "new_access", "expires_in": ISSUED_TTL_SECS });
            if let Some(issued) = issued {
                body["refresh_token"] = issued.into();
            }
            let server = MockServer::start().await;
            mount_token_endpoint(
                &server,
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body),
            )
            .await;
            let repo = seeded_repo(&stub_cred(in_secs(60)));
            let mgr = manager_with_server(repo.clone(), &server);

            mgr.refresh(&OAuthToken::new("existing_access"))
                .await
                .unwrap();

            let stored = stored_cred(&repo).unwrap();
            assert_eq!(
                stored.refresh_token.as_ref().map(OAuthToken::expose),
                Some(expected)
            );
        }

        #[tokio::test]
        async fn reports_unknown_expiry_for_lifetime_past_end_of_time() {
            let (_server, mgr) = refreshed_manager(
                ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(json!({
                    "access_token": "new_access",
                    "expires_in": u64::MAX,
                })),
            )
            .await;

            let renewed = mgr
                .refresh(&OAuthToken::new("existing_access"))
                .await
                .unwrap();

            assert_eq!(
                (renewed.access_token.expose(), renewed.expires_at),
                ("new_access", None)
            );
        }

        #[rstest]
        #[case::streamer(
            TwitchCredentialsManager::new,
            crate::credentials::TWITCH_CREDENTIAL_ID,
            "streamer_access"
        )]
        #[case::bot(
            TwitchCredentialsManager::for_bot,
            crate::credentials::TWITCH_BOT_CREDENTIAL_ID,
            crate::test_support::bot_account::BOT_ACCESS
        )]
        #[tokio::test]
        async fn rotates_only_own_role_row(
            #[case] manager_for: ManagerFor,
            #[case] role: &str,
            #[case] own_access: &str,
        ) {
            use crate::credentials::TWITCH_BOT_CREDENTIAL_ID;
            use crate::test_support::bot_account::{
                BOT_ACCESS, BOT_REFRESH, KeyedRepo, credential_json,
            };
            use crate::test_support::oauth_client_at;

            let server = MockServer::start().await;
            mount_token_endpoint(&server, rotating_token_endpoint()).await;
            let repo = Arc::new(KeyedRepo::default());
            repo.put(
                TWITCH_CREDENTIAL_ID,
                credential_json("streamer_access", "streamer_refresh", "1", "streamer"),
            );
            repo.put(
                TWITCH_BOT_CREDENTIAL_ID,
                credential_json(BOT_ACCESS, BOT_REFRESH, "2", "helper_bot"),
            );
            let other_role = if role == TWITCH_CREDENTIAL_ID {
                TWITCH_BOT_CREDENTIAL_ID
            } else {
                TWITCH_CREDENTIAL_ID
            };
            let other_before = repo.raw(other_role);
            let manager = manager_for(
                oauth_client_at(&server.uri(), "test_client_id"),
                Arc::clone(&repo) as Arc<dyn CredentialsRepo>,
            );

            manager.refresh(&OAuthToken::new(own_access)).await.unwrap();

            assert_eq!(
                (
                    repo.raw(role).unwrap().contains("new_access"),
                    repo.raw(other_role) == other_before
                ),
                (true, true)
            );
        }

        #[rstest]
        #[case::streamer(TwitchCredentialsManager::new, "streamer_access", "streamer_refresh")]
        #[case::bot(
            TwitchCredentialsManager::for_bot,
            crate::test_support::bot_account::BOT_ACCESS,
            crate::test_support::bot_account::BOT_REFRESH
        )]
        #[tokio::test]
        async fn posts_own_role_refresh_token(
            #[case] manager_for: ManagerFor,
            #[case] own_access: &str,
            #[case] own_refresh: &str,
        ) {
            use crate::credentials::TWITCH_BOT_CREDENTIAL_ID;
            use crate::test_support::bot_account::{
                BOT_ACCESS, BOT_REFRESH, KeyedRepo, credential_json,
            };
            use crate::test_support::oauth_client_at;

            let server = MockServer::start().await;
            mount_token_endpoint(&server, rotating_token_endpoint()).await;
            let repo = Arc::new(KeyedRepo::default());
            repo.put(
                TWITCH_CREDENTIAL_ID,
                credential_json("streamer_access", "streamer_refresh", "1", "streamer"),
            );
            repo.put(
                TWITCH_BOT_CREDENTIAL_ID,
                credential_json(BOT_ACCESS, BOT_REFRESH, "2", "helper_bot"),
            );
            let manager = manager_for(
                oauth_client_at(&server.uri(), "test_client_id"),
                repo as Arc<dyn CredentialsRepo>,
            );

            manager.refresh(&OAuthToken::new(own_access)).await.unwrap();

            let sent = server.received_requests().await.unwrap();
            assert!(String::from_utf8_lossy(&sent[0].body).contains(own_refresh));
        }
    }

    mod refresh_failure {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::bad_request(400)]
        #[case::unavailable(503)]
        fn never_logs_endpoint_response_body(#[case] status: u16) {
            let (_, lines) = failing_refresh(status);

            let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
            assert!(
                !forge_lines.is_empty(),
                "the refresh path must have logged something to inspect"
            );
            assert!(
                forge_lines.iter().all(|line| !line.mentions(BODY_SENTINEL)),
                "token-endpoint response body reached a log line"
            );
        }

        #[test]
        fn unavailable_error_carries_body_for_leak_fixture() {
            let (err, _) = failing_refresh(503);

            assert!(
                matches!(&err, PlatformError::Http { body, .. } if body.contains(BODY_SENTINEL)),
                "{err:?}"
            );
        }

        #[test]
        fn bad_request_requires_reauth() {
            let (err, _) = failing_refresh(400);

            assert!(
                matches!(err, PlatformError::ReauthRequired { .. }),
                "{err:?}"
            );
        }

        type WarnExpectation = fn(&forge_test_support::log_capture::CapturedLine) -> bool;

        #[rstest]
        #[case::bad_request_names_reauth(400, |line: &forge_test_support::log_capture::CapturedLine| {
            line.message().contains("re-authorization required") && line.field("status").is_none()
        })]
        #[case::unavailable_names_status(503, |line: &forge_test_support::log_capture::CapturedLine| {
            line.field("status") == Some("503")
        })]
        fn warns_with_shape_of_its_branch(
            #[case] status: u16,
            #[case] is_expected: WarnExpectation,
        ) {
            let (_, lines) = failing_refresh(status);

            let warns: Vec<_> = forge_test_support::log_capture::forge_lines(&lines)
                .into_iter()
                .filter(|line| line.level == tracing::Level::WARN)
                .collect();
            assert!(
                warns.iter().any(|line| is_expected(line)),
                "got {:?}",
                warns.iter().map(|l| &l.fields).collect::<Vec<_>>()
            );
        }
    }

    mod token_source {
        use super::*;
        use crate::helix::HelixTokenSource;

        async fn unavailable_refresh_error() -> String {
            let (_server, mgr) = refreshed_manager(
                ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE)
                    .set_body_json(json!({ "message": BODY_SENTINEL })),
            )
            .await;
            mgr.access_token().await.unwrap_err().to_string()
        }

        #[tokio::test]
        async fn error_omits_endpoint_body() {
            let rendered = unavailable_refresh_error().await;

            assert!(!rendered.contains(BODY_SENTINEL), "{rendered}");
        }

        #[tokio::test]
        async fn error_keeps_upstream_status() {
            let rendered = unavailable_refresh_error().await;

            assert!(rendered.contains("HTTP 503"), "{rendered}");
        }

        #[tokio::test]
        async fn requires_reauth_when_no_credential_stored() {
            let server = MockServer::start().await;
            let mgr = manager_with_server(Arc::new(MemoryCredentials::default()), &server);

            let err = mgr.access_token().await.unwrap_err();

            assert!(
                matches!(err, crate::error::TwitchError::ReauthRequired),
                "{err:?}"
            );
        }
    }

    mod single_flight {
        use super::*;

        #[tokio::test]
        async fn concurrent_refreshes_of_one_stale_token_post_once() {
            let (server, mgr) = refreshed_manager(rotating_token_endpoint()).await;
            let stale = OAuthToken::new("existing_access");

            let (first, second) = tokio::join!(mgr.refresh(&stale), mgr.refresh(&stale));

            assert_eq!(
                (
                    token_posts(&server).await,
                    first.unwrap().access_token.expose().to_owned(),
                    second.unwrap().access_token.expose().to_owned()
                ),
                (1, "new_access".to_owned(), "new_access".to_owned())
            );
        }

        #[tokio::test]
        async fn concurrent_proactive_and_reactive_renewals_post_once() {
            let (server, mgr) = refreshed_manager(rotating_token_endpoint()).await;
            let stale = OAuthToken::new("existing_access");

            let (first, second, reactive) = tokio::join!(
                mgr.get_valid_access_token(),
                mgr.get_valid_access_token(),
                mgr.refresh(&stale)
            );

            let tokens: Vec<String> = [
                first.unwrap(),
                second.unwrap(),
                reactive.unwrap().access_token,
            ]
            .iter()
            .map(|token| token.expose().to_owned())
            .collect();
            assert_eq!(
                (token_posts(&server).await, tokens),
                (1, vec!["new_access".to_owned(); 3])
            );
        }

        #[tokio::test]
        async fn bundle_refresh_verb_shares_manager_guard() {
            use forge_platform_core::BuiltinControl;

            let server = MockServer::start().await;
            mount_token_endpoint(&server, rotating_token_endpoint()).await;
            let repo: Arc<dyn CredentialsRepo> = seeded_repo(&stub_cred(far_expiry()));
            let mgr = Arc::new(manager_with_server(Arc::clone(&repo), &server));
            let platform = Arc::new(crate::chat_platform::TwitchPlatform::new(
                crate::config::ClientSettings {
                    client_id: "test_client_id".to_owned(),
                    endpoints: crate::test_support::unreachable_twitch_endpoints(),
                },
                crate::test_support::identity_holding(
                    crate::account::broadcaster::BroadcasterIdentity::new("user_1", "streamer"),
                )
                .1,
                repo,
                Arc::clone(&mgr),
                crate::subscriptions::SubscriptionTracker::default(),
                crate::test_support::unreachable_helix_gateway(),
                crate::lifecycle::TwitchLifecycle::new(),
            ));
            let bundle =
                crate::builtin::TwitchIntegrationBundle::new(Some("streamer".to_owned()), platform)
                    .unwrap();
            let stale = OAuthToken::new("existing_access");

            let (verb, direct) = tokio::join!(bundle.refresh_token(), mgr.refresh(&stale));

            assert_eq!(
                (verb.is_ok() && direct.is_ok(), token_posts(&server).await),
                (true, 1)
            );
        }
    }

    mod helix_refresher {
        use rstest::rstest;

        use super::*;
        use crate::error::TwitchError;
        use crate::helix::HelixTokenRefresher;

        #[rstest]
        #[case::rejected(Some(reqwest::StatusCode::BAD_REQUEST), true)]
        #[case::upstream_unavailable(Some(reqwest::StatusCode::SERVICE_UNAVAILABLE), false)]
        #[case::unreachable(None, false)]
        #[tokio::test]
        async fn asks_for_reauth_only_when_refresh_is_rejected(
            #[case] status: Option<reqwest::StatusCode>,
            #[case] reauth: bool,
        ) {
            let server = MockServer::start().await;
            let oauth_base = match status {
                Some(status) => {
                    mount_token_endpoint(&server, ResponseTemplate::new(status.as_u16())).await;
                    server.uri()
                }
                None => "http://127.0.0.1:0".to_owned(),
            };
            let mgr = TwitchCredentialsManager::new(
                crate::test_support::oauth_client_at(&oauth_base, "test_client_id"),
                seeded_repo(&stub_cred(far_expiry())),
            );

            let err = HelixTokenRefresher::refresh(&mgr, &OAuthToken::new("existing_access"))
                .await
                .unwrap_err();

            assert_eq!(
                matches!(err, TwitchError::ReauthRequired),
                reauth,
                "{err:?}"
            );
        }
    }

    mod expiry_watch {
        use rstest::rstest;

        use super::*;

        fn issued_expiry_window(before: SystemTime) -> std::ops::RangeInclusive<SystemTime> {
            let ttl = std::time::Duration::from_secs(ISSUED_TTL_SECS);
            (before + ttl)..=(SystemTime::now() + ttl)
        }

        #[tokio::test]
        async fn proactive_renewal_publishes_stored_expiry() {
            let (_server, mgr) = refreshed_manager(rotating_token_endpoint()).await;
            let mut expiry_rx = mgr.subscribe_expiry();
            let before = SystemTime::now();

            mgr.get_valid_access_token().await.unwrap();

            assert!(expiry_rx.has_changed().unwrap(), "no publish");
            assert!(issued_expiry_window(before).contains(&expiry_rx.borrow_and_update().unwrap()));
        }

        #[tokio::test]
        async fn reactive_refresh_publishes_stored_expiry() {
            let (_server, mgr) = refreshed_manager(rotating_token_endpoint()).await;
            let mut expiry_rx = mgr.subscribe_expiry();
            let before = SystemTime::now();

            mgr.refresh(&OAuthToken::new("existing_access"))
                .await
                .unwrap();

            assert!(expiry_rx.has_changed().unwrap(), "no publish");
            assert!(issued_expiry_window(before).contains(&expiry_rx.borrow_and_update().unwrap()));
        }

        #[tokio::test]
        async fn publishes_unknown_expiry_without_issued_lifetime() {
            let (_server, mgr) = refreshed_manager(
                ResponseTemplate::new(reqwest::StatusCode::OK.as_u16())
                    .set_body_json(json!({ "access_token": "new_access" })),
            )
            .await;
            let mut expiry_rx = mgr.subscribe_expiry();

            mgr.refresh(&OAuthToken::new("existing_access"))
                .await
                .unwrap();

            assert_eq!(
                (
                    expiry_rx.has_changed().unwrap(),
                    *expiry_rx.borrow_and_update()
                ),
                (true, None)
            );
        }

        #[derive(Clone, Copy)]
        enum Act {
            Refresh(&'static str),
            Proactive,
        }

        #[rstest]
        #[case::refresh_rejected(ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST.as_u16()), near_expiry(), false, Act::Refresh("existing_access"), true)]
        #[case::upstream_down(ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE.as_u16()), near_expiry(), false, Act::Refresh("existing_access"), true)]
        #[case::store_fails(
            rotating_token_endpoint(),
            near_expiry(),
            true,
            Act::Refresh("existing_access"),
            true
        )]
        #[case::already_rotated(
            rotating_token_endpoint(),
            near_expiry(),
            false,
            Act::Refresh("older_access"),
            false
        )]
        #[case::token_still_fresh(
            rotating_token_endpoint(),
            far_expiry(),
            false,
            Act::Proactive,
            false
        )]
        #[tokio::test]
        async fn stays_untouched_when_refresh_stores_nothing(
            #[case] response: ResponseTemplate,
            #[case] expires_at: SystemTime,
            #[case] store_fails: bool,
            #[case] act: Act,
            #[case] errors: bool,
        ) {
            let server = MockServer::start().await;
            mount_token_endpoint(&server, response).await;
            let seeded = seeded_repo(&stub_cred(expires_at));
            let repo: Arc<dyn CredentialsRepo> = if store_fails {
                Arc::new(StoreFailsRepo(seeded))
            } else {
                seeded
            };
            let mgr = manager_with_server(repo, &server);
            let expiry_rx = mgr.subscribe_expiry();

            let result = match act {
                Act::Refresh(token) => mgr.refresh(&OAuthToken::new(token)).await.map(drop),
                Act::Proactive => mgr.get_valid_access_token().await.map(drop),
            };

            assert_eq!(result.is_err(), errors, "case did not behave as arranged");
            assert_eq!(
                (expiry_rx.has_changed().unwrap(), *expiry_rx.borrow()),
                (false, None)
            );
        }
    }

    mod logging {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::presented_access("existing_access")]
        #[case::stored_refresh("existing_refresh")]
        #[case::issued_access("new_access")]
        #[case::issued_refresh("rotated_refresh")]
        fn successful_refresh_omits_token_text(#[case] secret: &str) {
            let (_, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async {
                    let (_server, mgr) = refreshed_manager(rotating_token_endpoint()).await;
                    mgr.refresh(&OAuthToken::new("existing_access"))
                        .await
                        .unwrap();
                });

            let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
            assert!(
                !forge_lines.is_empty(),
                "the refresh must have logged something to inspect"
            );
            assert!(forge_lines.iter().all(|line| !line.mentions(secret)));
        }
    }

    mod clear {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::streamer(
            TwitchCredentialsManager::new,
            crate::credentials::TWITCH_CREDENTIAL_ID
        )]
        #[case::bot(
            TwitchCredentialsManager::for_bot,
            crate::credentials::TWITCH_BOT_CREDENTIAL_ID
        )]
        fn waits_for_in_flight_refresh_then_signs_role_out(
            #[case] manager_for: ManagerFor,
            #[case] role: &'static str,
        ) {
            forge_test_support::run_with_quiescence(move |quiet| async move {
                use crate::test_support::bot_account::{
                    GatedRepo, KeyedRepo, StoreGate, credential_json,
                };
                use crate::test_support::oauth_client_at;

                let server = MockServer::start().await;
                mount_token_endpoint(&server, rotating_token_endpoint()).await;
                let rows = Arc::new(KeyedRepo::default());
                rows.put(
                    role,
                    credential_json("existing_access", "existing_refresh", "1", "streamer"),
                );
                let gate = StoreGate::armed();
                let repo: Arc<dyn CredentialsRepo> =
                    GatedRepo::over(Arc::clone(&rows), Arc::clone(&gate));
                let manager = Arc::new(manager_for(
                    oauth_client_at(&server.uri(), "test_client_id"),
                    repo,
                ));
                let expiry = manager.subscribe_expiry();
                let in_flight = tokio::spawn({
                    let manager = Arc::clone(&manager);
                    async move { manager.refresh(&OAuthToken::new("existing_access")).await }
                });
                gate.arrival().await;
                let clearing = tokio::spawn({
                    let manager = Arc::clone(&manager);
                    async move { manager.clear().await }
                });
                quiet.reached().await;
                let queued = tokio::spawn({
                    let manager = Arc::clone(&manager);
                    async move { manager.refresh(&OAuthToken::new("new_access")).await }
                });
                quiet.reached().await;
                let row_kept_while_refresh_held = rows.raw(role).is_some();
                gate.open();

                let refreshed = in_flight.await.unwrap();
                clearing.await.unwrap().unwrap();
                let queued = queued.await.unwrap();

                assert_eq!(
                    (
                        row_kept_while_refresh_held,
                        refreshed.is_ok(),
                        rows.raw(role),
                        matches!(queued, Err(PlatformError::ReauthRequired { .. })),
                        *expiry.borrow(),
                        token_posts(&server).await,
                    ),
                    (true, true, None, true, None, 1)
                );
            });
        }
    }

    mod revoke_grants {
        use rstest::rstest;
        use wiremock::matchers::body_string_contains;

        use super::*;

        const ACCESS: &str = "existing_access";
        const REFRESH: &str = "existing_refresh";

        async fn revoke_answering(token: &'static str, status: u16, server: &MockServer) {
            Mock::given(method("POST"))
                .and(path("/revoke"))
                .and(body_string_contains(format!("token={token}")))
                .respond_with(
                    ResponseTemplate::new(status)
                        .set_body_string(format!("upstream echoed {ACCESS} and {REFRESH}")),
                )
                .mount(server)
                .await;
        }

        async fn revoked_bodies(server: &MockServer) -> Vec<String> {
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .map(|request| String::from_utf8(request.body.clone()).unwrap())
                .collect()
        }

        async fn revoking(
            access_status: u16,
            refresh_status: u16,
        ) -> (
            MockServer,
            Arc<MemoryCredentials>,
            Result<(), PlatformError>,
        ) {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, access_status, &server).await;
            revoke_answering(REFRESH, refresh_status, &server).await;
            let repo = seeded_repo(&stub_cred(far_expiry()));
            let outcome = manager_with_server(repo.clone(), &server)
                .revoke_grants()
                .await;
            (server, repo, outcome)
        }

        #[tokio::test]
        async fn posts_both_tokens() {
            let (server, _, outcome) = revoking(200, 200).await;

            let bodies = revoked_bodies(&server).await;
            assert_eq!(
                (
                    outcome.is_ok(),
                    bodies.len(),
                    [ACCESS, REFRESH].iter().all(|token| bodies
                        .iter()
                        .any(|body| body.contains(&format!("token={token}"))))
                ),
                (true, 2, true),
                "{bodies:?}"
            );
        }

        #[tokio::test]
        async fn keeps_stored_row() {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, 200, &server).await;
            revoke_answering(REFRESH, 200, &server).await;
            let repo = seeded_repo(&stub_cred(far_expiry()));
            let row_before = repo.stored(TWITCH_CREDENTIAL_ID);

            manager_with_server(repo.clone(), &server)
                .revoke_grants()
                .await
                .unwrap();

            assert_eq!(repo.stored(TWITCH_CREDENTIAL_ID), row_before);
        }

        #[tokio::test]
        async fn succeeds_when_bad_request_marks_grant_already_dead() {
            let (server, _, outcome) = revoking(400, 400).await;

            assert_eq!(
                (outcome.is_ok(), revoked_bodies(&server).await.len()),
                (true, 2),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::access_token_fails(503, 200, 503)]
        #[case::refresh_token_fails(200, 502, 502)]
        #[tokio::test]
        async fn server_error_still_revokes_other_token(
            #[case] access_status: u16,
            #[case] refresh_status: u16,
            #[case] expected_status: u16,
        ) {
            let (server, _, outcome) = revoking(access_status, refresh_status).await;

            assert_eq!(
                (
                    matches!(outcome, Err(PlatformError::Http { status, .. }) if status == expected_status),
                    revoked_bodies(&server).await.len()
                ),
                (true, 2)
            );
        }

        #[tokio::test]
        async fn revokes_only_access_token_without_refresh_token() {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, 200, &server).await;
            let mut credential = stub_cred(far_expiry());
            credential.refresh_token = None;

            manager_with_server(seeded_repo(&credential), &server)
                .revoke_grants()
                .await
                .unwrap();

            let bodies = revoked_bodies(&server).await;
            assert_eq!(
                (bodies.len(), bodies[0].contains(&format!("token={ACCESS}"))),
                (1, true),
                "{bodies:?}"
            );
        }

        #[tokio::test]
        async fn succeeds_without_request_when_no_credential_stored() {
            let server = MockServer::start().await;
            let repo = Arc::new(MemoryCredentials::default());

            let outcome = manager_with_server(repo, &server).revoke_grants().await;

            assert_eq!(
                (
                    outcome.is_ok(),
                    server.received_requests().await.unwrap().len()
                ),
                (true, 0),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::access(ACCESS)]
        #[case::refresh(REFRESH)]
        #[tokio::test]
        async fn failure_display_omits_token(#[case] token: &str) {
            let (_, _, outcome) = revoking(503, 503).await;

            let shown = outcome.unwrap_err().to_string();
            assert!(!shown.contains(token), "{shown}");
        }

        #[rstest]
        #[case::access(ACCESS)]
        #[case::refresh(REFRESH)]
        fn failure_logs_omit_token(#[case] token: &str) {
            let (_, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async {
                    revoking(503, 503).await.2.unwrap_err();
                });

            let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
            assert!(!forge_lines.is_empty(), "the revoke must have logged");
            assert!(forge_lines.iter().all(|line| !line.mentions(token)));
        }
    }
}
