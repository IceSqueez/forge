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

    #[tokio::test]
    async fn get_valid_access_token_returns_stored_token_without_refresh_when_far_from_expiry() {
        let server = MockServer::start().await;
        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(3600));
        let mgr = manager_with_server(seeded_repo(&cred), &server);

        let token = mgr.get_valid_access_token().await.unwrap();
        assert_eq!(token.expose(), "existing_access");

        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "refresh endpoint must not be called for a fresh credential"
        );
    }

    #[tokio::test]
    async fn get_valid_access_token_returns_reauth_required_when_no_credential_stored() {
        let server = MockServer::start().await;
        let mgr = manager_with_server(Arc::new(MemoryCredentials::default()), &server);

        let err = mgr.get_valid_access_token().await.unwrap_err();
        assert!(
            matches!(err, PlatformError::ReauthRequired { .. }),
            "expected ReauthRequired when no credential exists, got: {err}"
        );
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "no network call expected when credentials are absent"
        );
    }

    #[tokio::test]
    async fn refresh_persists_rotated_refresh_token_returned_by_upstream() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                    "access_token": "new_access",
                    "refresh_token": "rotated_refresh",
                    "expires_in": 14400,
                })),
            )
            .mount(&server)
            .await;

        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(60));
        let repo = seeded_repo(&cred);
        let mgr = manager_with_server(repo.clone(), &server);

        let stale_access = OAuthToken::new("existing_access");
        mgr.refresh(&stale_access).await.unwrap();

        let stored = stored_cred(&repo).unwrap();
        assert_eq!(
            stored.refresh_token.as_ref().map(OAuthToken::expose),
            Some("rotated_refresh"),
            "rotated refresh_token from upstream must replace the prior one"
        );
        assert_eq!(stored.access_token.expose(), "new_access");
    }

    #[tokio::test]
    async fn refresh_retains_prior_refresh_token_when_upstream_omits_it() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                    "access_token": "new_access_only",
                    "expires_in": 14400,
                })),
            )
            .mount(&server)
            .await;

        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(60));
        let repo = seeded_repo(&cred);
        let mgr = manager_with_server(repo.clone(), &server);

        let stale_access = OAuthToken::new("existing_access");
        mgr.refresh(&stale_access).await.unwrap();

        let stored = stored_cred(&repo).unwrap();
        assert_eq!(
            stored.refresh_token.as_ref().map(OAuthToken::expose),
            Some("existing_refresh"),
            "prior refresh_token must be retained when upstream omits a new one"
        );
    }

    const BODY_SENTINEL: &str = "REFRESH_BODY_SENTINEL_p3k";

    fn failing_refresh(
        status: u16,
    ) -> (
        PlatformError,
        Vec<forge_test_support::log_capture::CapturedLine>,
    ) {
        forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async move {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/token"))
                .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                    "error": "invalid_grant",
                    "error_description": BODY_SENTINEL,
                })))
                .mount(&server)
                .await;

            let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(60));
            let mgr = manager_with_server(seeded_repo(&cred), &server);
            mgr.refresh(&OAuthToken::new("existing_access"))
                .await
                .unwrap_err()
        })
    }

    #[test]
    fn token_refresh_failure_never_logs_the_endpoint_response_body() {
        for status in [400, 503] {
            let (err, lines) = failing_refresh(status);
            match (status, &err) {
                (400, PlatformError::ReauthRequired { .. }) => {}
                (503, PlatformError::Http { body, .. }) => assert!(
                    body.contains(BODY_SENTINEL),
                    "fixture must reproduce the leak vector: the error itself carries the body"
                ),
                _ => panic!("HTTP {status} surfaced the wrong error shape: {err:?}"),
            }

            let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
            assert!(
                !forge_lines.is_empty(),
                "HTTP {status}: the refresh path must have logged something to inspect"
            );
            for line in forge_lines {
                assert!(
                    !line.mentions(BODY_SENTINEL),
                    "HTTP {status}: token-endpoint response body reached a {} line: {:?}",
                    line.level,
                    line.fields
                );
            }
        }
    }

    type WarnExpectation = fn(&forge_test_support::log_capture::CapturedLine) -> bool;

    #[test]
    fn token_refresh_failure_warns_with_the_shape_of_its_branch() {
        let cases: Vec<(u16, WarnExpectation)> = vec![
            (400, |line| {
                line.message().contains("re-authorization required")
                    && line.field("status").is_none()
            }),
            (503, |line| line.field("status") == Some("503")),
        ];

        for (status, is_expected) in cases {
            let (_, lines) = failing_refresh(status);
            let warns: Vec<_> = forge_test_support::log_capture::forge_lines(&lines)
                .into_iter()
                .filter(|line| line.level == tracing::Level::WARN)
                .collect();

            assert!(
                warns.iter().any(|line| is_expected(line)),
                "HTTP {status}: no WARN line reported the expected branch shape; got {:?}",
                warns.iter().map(|l| &l.fields).collect::<Vec<_>>()
            );
        }
    }

    #[tokio::test]
    async fn token_source_error_reports_the_refresh_shape_without_the_endpoint_body() {
        use crate::helix::HelixTokenSource;

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE).set_body_json(
                    json!({
                        "message": BODY_SENTINEL,
                    }),
                ),
            )
            .mount(&server)
            .await;
        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(60));
        let mgr = manager_with_server(seeded_repo(&cred), &server);

        let rendered = mgr.access_token().await.unwrap_err().to_string();

        assert!(
            !rendered.contains(BODY_SENTINEL),
            "token-endpoint response body reached the TwitchError string: {rendered}"
        );
        assert!(
            rendered.contains("HTTP 503"),
            "the upstream status must survive so an operator can tell a 5xx from a network drop; \
             got: {rendered}"
        );
    }

    #[tokio::test]
    async fn helix_token_source_returns_reauth_required_when_no_credential() {
        use crate::helix::HelixTokenSource;

        let server = MockServer::start().await;
        let mgr = manager_with_server(Arc::new(MemoryCredentials::default()), &server);

        let err = mgr.access_token().await.unwrap_err();
        assert!(
            matches!(err, crate::error::TwitchError::ReauthRequired),
            "HelixTokenSource must map missing credential to TwitchError::ReauthRequired, got: {err:?}"
        );
    }

    fn rotating_token_endpoint() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(json!({
            "access_token": "new_access",
            "refresh_token": "rotated_refresh",
            "expires_in": 14400,
        }))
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

    #[tokio::test]
    async fn concurrent_refreshes_of_one_stale_token_post_the_refresh_token_once() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(rotating_token_endpoint())
            .mount(&server)
            .await;
        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(60));
        let mgr = manager_with_server(seeded_repo(&cred), &server);
        let stale = OAuthToken::new("existing_access");

        let (first, second) = tokio::join!(mgr.refresh(&stale), mgr.refresh(&stale));

        assert_eq!(
            token_posts(&server).await,
            1,
            "the refresh waiting on the guard must reuse the rotated pair, not post again"
        );
        for renewed in [first, second] {
            assert_eq!(renewed.unwrap().access_token.expose(), "new_access");
        }
    }

    #[tokio::test]
    async fn concurrent_proactive_and_reactive_renewals_post_the_refresh_token_once() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(rotating_token_endpoint())
            .mount(&server)
            .await;
        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(60));
        let mgr = manager_with_server(seeded_repo(&cred), &server);
        let stale = OAuthToken::new("existing_access");

        let (first, second, reactive) = tokio::join!(
            mgr.get_valid_access_token(),
            mgr.get_valid_access_token(),
            mgr.refresh(&stale)
        );

        assert_eq!(
            token_posts(&server).await,
            1,
            "every renewal waiting on the guard must reuse the rotated pair"
        );
        for token in [
            first.unwrap(),
            second.unwrap(),
            reactive.unwrap().access_token,
        ] {
            assert_eq!(token.expose(), "new_access");
        }
    }

    #[tokio::test]
    async fn the_bundle_refresh_verb_shares_the_single_flight_of_the_manager_it_was_given() {
        use forge_platform_core::BuiltinControl;

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(rotating_token_endpoint())
            .mount(&server)
            .await;
        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(3600));
        let repo: Arc<dyn CredentialsRepo> = seeded_repo(&cred);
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

        assert!(verb.is_ok() && direct.is_ok());
        assert_eq!(
            token_posts(&server).await,
            1,
            "the Refresh verb and every other consumer of the credential row must share one \
             refresh guard, or both post the same rotating refresh token"
        );
    }

    #[tokio::test]
    async fn the_helix_refresher_asks_for_reauth_only_when_the_refresh_is_rejected() {
        use crate::error::TwitchError;
        use crate::helix::HelixTokenRefresher;

        let cases = [
            (Some(reqwest::StatusCode::BAD_REQUEST), false),
            (Some(reqwest::StatusCode::SERVICE_UNAVAILABLE), true),
            (None, true),
        ];

        for (status, transient) in cases {
            let server = MockServer::start().await;
            let oauth_base = match status {
                Some(status) => {
                    Mock::given(method("POST"))
                        .and(path("/token"))
                        .respond_with(ResponseTemplate::new(status.as_u16()))
                        .mount(&server)
                        .await;
                    server.uri()
                }
                None => "http://127.0.0.1:0".to_owned(),
            };
            let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(3600));
            let mgr = TwitchCredentialsManager::new(
                crate::test_support::oauth_client_at(&oauth_base, "test_client_id"),
                seeded_repo(&cred),
            );

            let err = HelixTokenRefresher::refresh(&mgr, &OAuthToken::new("existing_access"))
                .await
                .unwrap_err();

            assert_eq!(
                matches!(err, TwitchError::ReauthRequired),
                !transient,
                "status {status:?}: only a rejected refresh may ask for reauth, a transient \
                 failure must stay retryable; got {err:?}"
            );
        }
    }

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

    const ISSUED_TTL_SECS: u64 = 14400;

    async fn mount_token_endpoint(server: &MockServer, response: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(response)
            .mount(server)
            .await;
    }

    fn issued_expiry_window(before: SystemTime) -> std::ops::RangeInclusive<SystemTime> {
        let ttl = std::time::Duration::from_secs(ISSUED_TTL_SECS);
        (before + ttl)..=(SystemTime::now() + ttl)
    }

    #[tokio::test]
    async fn each_refresh_path_publishes_the_expiry_it_stored() {
        let near_expiry = SystemTime::now() + std::time::Duration::from_secs(10);
        for path_name in ["proactive", "retry_after_unauthorized"] {
            let server = MockServer::start().await;
            mount_token_endpoint(&server, rotating_token_endpoint()).await;
            let mgr = manager_with_server(seeded_repo(&stub_cred(near_expiry)), &server);
            let mut expiry_rx = mgr.subscribe_expiry();
            assert_eq!(
                *expiry_rx.borrow(),
                None,
                "{path_name}: nothing published yet"
            );
            let before = SystemTime::now();

            match path_name {
                "proactive" => {
                    mgr.get_valid_access_token().await.unwrap();
                }
                _ => {
                    mgr.refresh(&OAuthToken::new("existing_access"))
                        .await
                        .unwrap();
                }
            }

            assert!(expiry_rx.has_changed().unwrap(), "{path_name}: no publish");
            let published = expiry_rx.borrow_and_update().unwrap();
            assert!(
                issued_expiry_window(before).contains(&published),
                "{path_name}: published expiry is not now plus the issued lifetime"
            );
        }
    }

    #[tokio::test]
    async fn refresh_without_issued_lifetime_publishes_an_unknown_expiry() {
        let server = MockServer::start().await;
        mount_token_endpoint(
            &server,
            ResponseTemplate::new(reqwest::StatusCode::OK.as_u16())
                .set_body_json(json!({ "access_token": "new_access" })),
        )
        .await;
        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(10));
        let mgr = manager_with_server(seeded_repo(&cred), &server);
        let mut expiry_rx = mgr.subscribe_expiry();

        mgr.refresh(&OAuthToken::new("existing_access"))
            .await
            .unwrap();

        assert!(expiry_rx.has_changed().unwrap());
        assert_eq!(*expiry_rx.borrow_and_update(), None);
    }

    #[tokio::test]
    async fn a_lifetime_past_the_end_of_time_refreshes_with_an_unknown_expiry() {
        let server = MockServer::start().await;
        mount_token_endpoint(
            &server,
            ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(json!({
                "access_token": "new_access",
                "expires_in": u64::MAX,
            })),
        )
        .await;
        let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(10));
        let mgr = manager_with_server(seeded_repo(&cred), &server);

        let renewed = mgr
            .refresh(&OAuthToken::new("existing_access"))
            .await
            .unwrap();

        assert_eq!(renewed.access_token.expose(), "new_access");
        assert_eq!(renewed.expires_at, None);
    }

    #[tokio::test]
    async fn refresh_that_stores_nothing_leaves_the_expiry_watch_untouched() {
        #[derive(Clone, Copy)]
        enum Case {
            Rejected,
            UpstreamDown,
            StoreFails,
            AlreadyRotated,
            FreshToken,
        }
        let near_expiry = SystemTime::now() + std::time::Duration::from_secs(10);
        let far_expiry = SystemTime::now() + std::time::Duration::from_secs(3600);
        let cases = [
            (Case::Rejected, true),
            (Case::UpstreamDown, true),
            (Case::StoreFails, true),
            (Case::AlreadyRotated, false),
            (Case::FreshToken, false),
        ];

        for (case, errors) in cases {
            let server = MockServer::start().await;
            let response = match case {
                Case::Rejected => ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST.as_u16()),
                Case::UpstreamDown => {
                    ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE.as_u16())
                }
                _ => rotating_token_endpoint(),
            };
            mount_token_endpoint(&server, response).await;
            let seeded = match case {
                Case::FreshToken => seeded_repo(&stub_cred(far_expiry)),
                _ => seeded_repo(&stub_cred(near_expiry)),
            };
            let repo: Arc<dyn CredentialsRepo> = match case {
                Case::StoreFails => Arc::new(StoreFailsRepo(seeded)),
                _ => seeded,
            };
            let mgr = manager_with_server(repo, &server);
            let expiry_rx = mgr.subscribe_expiry();

            let result = match case {
                Case::AlreadyRotated => mgr
                    .refresh(&OAuthToken::new("older_access"))
                    .await
                    .map(drop),
                Case::FreshToken => mgr.get_valid_access_token().await.map(drop),
                _ => mgr
                    .refresh(&OAuthToken::new("existing_access"))
                    .await
                    .map(drop),
            };

            assert_eq!(result.is_err(), errors, "case did not behave as arranged");
            assert!(!expiry_rx.has_changed().unwrap(), "an expiry was published");
            assert_eq!(*expiry_rx.borrow(), None);
        }
    }

    #[test]
    fn successful_refresh_logs_no_token_text() {
        let (_, lines) =
            forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async {
                let server = MockServer::start().await;
                mount_token_endpoint(&server, rotating_token_endpoint()).await;
                let cred = stub_cred(SystemTime::now() + std::time::Duration::from_secs(10));
                let mgr = manager_with_server(seeded_repo(&cred), &server);
                mgr.refresh(&OAuthToken::new("existing_access"))
                    .await
                    .unwrap();
            });

        let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
        assert!(
            !forge_lines.is_empty(),
            "the refresh must have logged something to inspect"
        );
        for secret in [
            "existing_access",
            "existing_refresh",
            "new_access",
            "rotated_refresh",
        ] {
            assert!(
                forge_lines.iter().all(|line| !line.mentions(secret)),
                "token text {secret} reached a log line"
            );
        }
    }

    #[tokio::test]
    async fn refreshing_one_role_rotates_only_that_roles_row() {
        use crate::credentials::TWITCH_BOT_CREDENTIAL_ID;
        use crate::test_support::bot_account::{
            BOT_ACCESS, BOT_REFRESH, KeyedRepo, credential_json,
        };
        use crate::test_support::oauth_client_at;

        for refreshed_role in [TWITCH_BOT_CREDENTIAL_ID, TWITCH_CREDENTIAL_ID] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/token"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                        "access_token": "rotated_access",
                        "refresh_token": "rotated_refresh",
                        "expires_in": 14400,
                    })),
                )
                .mount(&server)
                .await;
            let repo = Arc::new(KeyedRepo::default());
            repo.put(
                TWITCH_CREDENTIAL_ID,
                credential_json("streamer_access", "streamer_refresh", "1", "streamer"),
            );
            repo.put(
                TWITCH_BOT_CREDENTIAL_ID,
                credential_json(BOT_ACCESS, BOT_REFRESH, "2", "helper_bot"),
            );
            let (manager, failed_access, other_role, own_refresh) =
                if refreshed_role == TWITCH_BOT_CREDENTIAL_ID {
                    (
                        TwitchCredentialsManager::for_bot(
                            oauth_client_at(&server.uri(), "test_client_id"),
                            Arc::clone(&repo) as Arc<dyn CredentialsRepo>,
                        ),
                        BOT_ACCESS,
                        TWITCH_CREDENTIAL_ID,
                        BOT_REFRESH,
                    )
                } else {
                    (
                        manager_with_server(Arc::clone(&repo) as Arc<dyn CredentialsRepo>, &server),
                        "streamer_access",
                        TWITCH_BOT_CREDENTIAL_ID,
                        "streamer_refresh",
                    )
                };
            let other_before = repo.raw(other_role);

            manager
                .refresh(&OAuthToken::new(failed_access))
                .await
                .unwrap();

            assert!(
                repo.raw(refreshed_role).unwrap().contains("rotated_access"),
                "{refreshed_role} must hold the rotated token"
            );
            assert_eq!(
                repo.raw(other_role),
                other_before,
                "refreshing {refreshed_role} must leave {other_role} untouched"
            );
            let sent = server.received_requests().await.unwrap();
            assert!(
                String::from_utf8_lossy(&sent[0].body).contains(own_refresh),
                "{refreshed_role} must refresh with its own refresh token"
            );
        }
    }

    #[test]
    fn clear_during_an_in_flight_refresh_waits_and_leaves_each_role_signed_out() {
        forge_test_support::run_with_quiescence(|quiet| async move {
            use crate::credentials::TWITCH_BOT_CREDENTIAL_ID;
            use crate::test_support::bot_account::{
                GatedRepo, KeyedRepo, StoreGate, credential_json,
            };
            use crate::test_support::oauth_client_at;

            for role in [TWITCH_CREDENTIAL_ID, TWITCH_BOT_CREDENTIAL_ID] {
                let server = MockServer::start().await;
                Mock::given(method("POST"))
                    .and(path("/token"))
                    .respond_with(rotating_token_endpoint())
                    .mount(&server)
                    .await;
                let rows = Arc::new(KeyedRepo::default());
                rows.put(
                    role,
                    credential_json("existing_access", "existing_refresh", "1", "streamer"),
                );
                let gate = StoreGate::armed();
                let repo: Arc<dyn CredentialsRepo> =
                    GatedRepo::over(Arc::clone(&rows), Arc::clone(&gate));
                let oauth = oauth_client_at(&server.uri(), "test_client_id");
                let manager = Arc::new(if role == TWITCH_CREDENTIAL_ID {
                    TwitchCredentialsManager::new(oauth, repo)
                } else {
                    TwitchCredentialsManager::for_bot(oauth, repo)
                });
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
                    (true, true, None, true, None, 1),
                    "{role}"
                );
            }
        });
    }

    mod revoke_grants {
        use wiremock::matchers::body_string_contains;

        use super::*;

        const ACCESS: &str = "existing_access";
        const REFRESH: &str = "existing_refresh";

        fn far_future() -> SystemTime {
            SystemTime::now() + std::time::Duration::from_secs(3600)
        }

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

        #[tokio::test]
        async fn posts_both_tokens_with_the_client_id_and_keeps_the_stored_row() {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, 200, &server).await;
            revoke_answering(REFRESH, 200, &server).await;
            let repo = seeded_repo(&stub_cred(far_future()));
            let row_before = repo.stored(TWITCH_CREDENTIAL_ID);

            manager_with_server(repo.clone(), &server)
                .revoke_grants()
                .await
                .unwrap();

            let bodies = revoked_bodies(&server).await;
            assert_eq!(bodies.len(), 2, "{bodies:?}");
            for token in [ACCESS, REFRESH] {
                assert!(
                    bodies
                        .iter()
                        .any(|body| body.contains(&format!("token={token}"))),
                    "{token} was never revoked: {bodies:?}"
                );
            }
            assert!(
                bodies
                    .iter()
                    .all(|body| body.contains("client_id=test_client_id")),
                "{bodies:?}"
            );
            assert_eq!(repo.stored(TWITCH_CREDENTIAL_ID), row_before);
        }

        #[tokio::test]
        async fn treats_bad_request_as_an_already_dead_grant() {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, 400, &server).await;
            revoke_answering(REFRESH, 400, &server).await;
            let repo = seeded_repo(&stub_cred(far_future()));

            let outcome = manager_with_server(repo, &server).revoke_grants().await;

            assert!(outcome.is_ok(), "{outcome:?}");
            assert_eq!(revoked_bodies(&server).await.len(), 2);
        }

        #[tokio::test]
        async fn a_server_error_on_the_access_token_still_revokes_the_refresh_token() {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, 503, &server).await;
            revoke_answering(REFRESH, 200, &server).await;
            let repo = seeded_repo(&stub_cred(far_future()));

            let outcome = manager_with_server(repo, &server).revoke_grants().await;

            assert!(
                matches!(outcome, Err(PlatformError::Http { status: 503, .. })),
                "{outcome:?}"
            );
            let bodies = revoked_bodies(&server).await;
            assert!(
                bodies
                    .iter()
                    .any(|body| body.contains(&format!("token={REFRESH}"))),
                "{bodies:?}"
            );
        }

        #[tokio::test]
        async fn a_server_error_on_the_refresh_token_fails_after_the_access_token_was_revoked() {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, 200, &server).await;
            revoke_answering(REFRESH, 502, &server).await;
            let repo = seeded_repo(&stub_cred(far_future()));

            let outcome = manager_with_server(repo, &server).revoke_grants().await;

            assert!(
                matches!(outcome, Err(PlatformError::Http { status: 502, .. })),
                "{outcome:?}"
            );
            assert_eq!(revoked_bodies(&server).await.len(), 2);
        }

        #[tokio::test]
        async fn a_credential_without_a_refresh_token_revokes_only_the_access_token() {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, 200, &server).await;
            let mut credential = stub_cred(far_future());
            credential.refresh_token = None;
            let repo = seeded_repo(&credential);

            manager_with_server(repo, &server)
                .revoke_grants()
                .await
                .unwrap();

            let bodies = revoked_bodies(&server).await;
            assert_eq!(bodies.len(), 1, "{bodies:?}");
            assert!(bodies[0].contains(&format!("token={ACCESS}")));
        }

        #[tokio::test]
        async fn without_a_stored_credential_it_succeeds_and_sends_nothing() {
            let server = MockServer::start().await;
            let repo = Arc::new(MemoryCredentials::default());

            let outcome = manager_with_server(repo.clone(), &server)
                .revoke_grants()
                .await;

            assert!(outcome.is_ok(), "{outcome:?}");
            assert!(server.received_requests().await.unwrap().is_empty());
            assert_eq!(repo.stored(TWITCH_CREDENTIAL_ID), None);
        }

        #[tokio::test]
        async fn a_failed_revoke_carries_no_token_text_in_its_display() {
            let server = MockServer::start().await;
            revoke_answering(ACCESS, 503, &server).await;
            revoke_answering(REFRESH, 503, &server).await;
            let repo = seeded_repo(&stub_cred(far_future()));

            let error = manager_with_server(repo, &server)
                .revoke_grants()
                .await
                .unwrap_err();

            let shown = error.to_string();
            for token in [ACCESS, REFRESH] {
                assert!(!shown.contains(token), "{token} leaked into {shown}");
            }
        }

        #[test]
        fn a_failed_revoke_logs_no_token_text() {
            let (_, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async {
                    let server = MockServer::start().await;
                    revoke_answering(ACCESS, 503, &server).await;
                    revoke_answering(REFRESH, 503, &server).await;
                    let repo = seeded_repo(&stub_cred(far_future()));
                    manager_with_server(repo, &server)
                        .revoke_grants()
                        .await
                        .unwrap_err();
                });

            let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
            assert!(!forge_lines.is_empty(), "the revoke must have logged");
            for token in [ACCESS, REFRESH] {
                assert!(
                    forge_lines.iter().all(|line| !line.mentions(token)),
                    "{token} reached a log line"
                );
            }
        }
    }
}
