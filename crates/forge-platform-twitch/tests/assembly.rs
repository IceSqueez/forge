#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_events::EventPublisher;
use forge_platform_core::PlatformEndpoints;
use forge_platform_twitch::credentials::{StoredCredential, store_credential};
use forge_platform_twitch::{TWITCH_CREDENTIAL_ID, TwitchAssembly};
use forge_registry::SubActionRegistry;
use forge_storage::{CredentialId, CredentialsRepo, StorageError};
use forge_types::OAuthToken;
use time::OffsetDateTime;

#[derive(Default)]
struct CountingRepo {
    rows: Mutex<BTreeMap<String, String>>,
    streamer_loads: AtomicUsize,
    load_fails: AtomicBool,
}

#[async_trait]
impl CredentialsRepo for CountingRepo {
    async fn store(&self, id: &CredentialId, plaintext_bundle: &str) -> Result<(), StorageError> {
        self.rows
            .lock()
            .unwrap()
            .insert(id.to_string(), plaintext_bundle.to_owned());
        Ok(())
    }

    async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
        if id.to_string() == TWITCH_CREDENTIAL_ID {
            self.streamer_loads.fetch_add(1, Ordering::SeqCst);
            if self.load_fails.load(Ordering::SeqCst) {
                return Err(StorageError::Decryption);
            }
        }
        Ok(self.rows.lock().unwrap().get(&id.to_string()).cloned())
    }

    async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
        Ok(self.rows.lock().unwrap().remove(&id.to_string()).is_some())
    }

    async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .keys()
            .map(|id| CredentialId::new(id.clone()))
            .collect())
    }

    async fn last_refresh(&self, _: &CredentialId) -> Result<Option<OffsetDateTime>, StorageError> {
        Ok(None)
    }

    async fn mark_refreshed(&self, _: &CredentialId) -> Result<(), StorageError> {
        Ok(())
    }
}

fn assembly_over(repo: &Arc<CountingRepo>) -> TwitchAssembly {
    let bus: Arc<dyn EventPublisher> = Arc::new(forge_events::test_support::NullPublisher);
    TwitchAssembly::new(
        &mut SubActionRegistry::new(),
        Arc::clone(repo) as Arc<dyn CredentialsRepo>,
        &bus,
        &PlatformEndpoints::default(),
        "assembly-test-client".to_owned(),
    )
    .unwrap()
}

async fn store_streamer(repo: &CountingRepo, login: &str) {
    store_credential(
        repo,
        &StoredCredential {
            access_token: OAuthToken::new("access"),
            refresh_token: Some(OAuthToken::new("refresh")),
            user_id: "4242".to_owned(),
            login: login.to_owned(),
            expires_at: None,
        },
    )
    .await
    .unwrap();
}

mod open_session {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn reads_stored_identity_once() {
        let repo = Arc::new(CountingRepo::default());
        store_streamer(&repo, "streamer").await;
        let assembly = assembly_over(&repo);
        let before = repo.streamer_loads.load(Ordering::SeqCst);

        assembly.open_session().await.unwrap();

        assert_eq!(repo.streamer_loads.load(Ordering::SeqCst) - before, 1);
    }

    #[rstest]
    #[case::with_login("streamer")]
    #[case::without_login("")]
    #[tokio::test]
    async fn yields_bundle_for_stored_identity(#[case] login: &str) {
        let repo = Arc::new(CountingRepo::default());
        store_streamer(&repo, login).await;
        let assembly = assembly_over(&repo);

        let session = assembly.open_session().await.unwrap();

        assert!(session.into_bundle().is_some());
    }

    #[tokio::test]
    async fn yields_no_bundle_without_stored_credentials() {
        let repo = Arc::new(CountingRepo::default());
        let assembly = assembly_over(&repo);

        let session = assembly.open_session().await.unwrap();

        assert!(session.into_bundle().is_none());
    }

    #[tokio::test]
    async fn fails_on_unreadable_credential_store() {
        let repo = Arc::new(CountingRepo::default());
        let assembly = assembly_over(&repo);
        repo.load_fails.store(true, Ordering::SeqCst);

        assert!(assembly.open_session().await.is_err());
    }
}

#[tokio::test]
async fn reports_configured_once_credentials_are_stored() {
    let repo = Arc::new(CountingRepo::default());
    let assembly = assembly_over(&repo);
    let before = assembly.is_configured().await.unwrap();

    store_streamer(&repo, "streamer").await;
    let after = assembly.is_configured().await.unwrap();

    assert_eq!((before, after), (false, true));
}

mod streamer_in_account_roles {
    use std::ffi::OsString;
    use std::time::Duration;

    use forge_platform_core::SignInCancelled;
    use forge_platform_twitch::endpoint_surfaces::{ENDPOINT_SURFACES, TWITCH_API, TWITCH_OAUTH};
    use serde_json::json;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    const HANG_GUARD: Duration = Duration::from_secs(30);
    const SIGNED_IN_ID: &str = "5150";

    async fn granting(server: &MockServer, login: &str) {
        let answers = [
            (
                "/oauth2/device",
                json!({
                    "device_code": "DEV123",
                    "user_code": "WXYZ-1234",
                    "verification_uri": "https://www.twitch.tv/activate",
                    "expires_in": 600,
                    "interval": 1
                }),
            ),
            (
                "/oauth2/token",
                json!({ "access_token": "granted-access", "expires_in": 3600 }),
            ),
            (
                "/oauth2/validate",
                json!({
                    "client_id": "assembly-test-client",
                    "login": login,
                    "user_id": SIGNED_IN_ID,
                    "scopes": []
                }),
            ),
            (
                "/helix/users",
                json!({ "data": [{ "id": SIGNED_IN_ID, "login": login }] }),
            ),
        ];
        for (route, body) in answers {
            Mock::given(path(route))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body))
                .mount(server)
                .await;
        }
    }

    fn assembly_at(repo: &Arc<CountingRepo>, server: &MockServer) -> TwitchAssembly {
        let oauth_base = format!("{}/oauth2", server.uri());
        let api_base = server.uri();
        let endpoints = PlatformEndpoints::resolve(ENDPOINT_SURFACES, move |variable| {
            if variable == TWITCH_OAUTH.env_var() {
                Some(OsString::from(oauth_base.clone()))
            } else if variable == TWITCH_API.env_var() {
                Some(OsString::from(api_base.clone()))
            } else {
                None
            }
        })
        .unwrap();
        let bus: Arc<dyn EventPublisher> = Arc::new(forge_events::test_support::NullPublisher);
        TwitchAssembly::new(
            &mut SubActionRegistry::new(),
            Arc::clone(repo) as Arc<dyn CredentialsRepo>,
            &bus,
            &endpoints,
            "assembly-test-client".to_owned(),
        )
        .unwrap()
    }

    async fn sign_in(assembly: &TwitchAssembly) {
        let never: SignInCancelled = Box::pin(std::future::pending());
        let mut attempt = assembly.device_code_sign_in().attempt();
        attempt.start().await.unwrap();
        tokio::time::timeout(HANG_GUARD, attempt.complete(never))
            .await
            .unwrap()
            .unwrap();
    }

    fn sender_account(assembly: &TwitchAssembly) -> Option<String> {
        assembly
            .account_roles()
            .watch()
            .current()
            .sender
            .map(|line| line.account)
    }

    #[tokio::test]
    async fn sign_in_shows_new_streamer_as_sender() {
        let server = MockServer::start().await;
        granting(&server, "fresh_streamer").await;
        let assembly = assembly_at(&Arc::new(CountingRepo::default()), &server);

        sign_in(&assembly).await;

        assert_eq!(
            sender_account(&assembly).as_deref(),
            Some("@fresh_streamer")
        );
    }

    #[tokio::test]
    async fn sign_in_as_another_streamer_replaces_previous_sender() {
        let server = MockServer::start().await;
        granting(&server, "next_streamer").await;
        let repo = Arc::new(CountingRepo::default());
        store_streamer(&repo, "previous_streamer").await;
        let assembly = assembly_at(&repo, &server);
        assembly.bot().sync_status().await;
        assert_eq!(
            sender_account(&assembly).as_deref(),
            Some("@previous_streamer")
        );

        sign_in(&assembly).await;

        assert_eq!(sender_account(&assembly).as_deref(), Some("@next_streamer"));
    }

    #[tokio::test]
    async fn clear_removes_streamer_from_sender() {
        let repo = Arc::new(CountingRepo::default());
        store_streamer(&repo, "streamer").await;
        let assembly = assembly_over(&repo);
        assembly.bot().sync_status().await;
        assert_eq!(sender_account(&assembly).as_deref(), Some("@streamer"));

        assembly.credentials_manager().clear().await.unwrap();

        assert_eq!(sender_account(&assembly), None);
    }
}
