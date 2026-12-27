use std::sync::Arc;

use forge_events::EventPublisher;
use forge_storage::{CredentialId, CredentialsRepo, StorageError};
use forge_types::Secret;
use serde::{Deserialize, Serialize};

use crate::error::VTubeError;
use crate::vts::endpoint::{DEFAULT_VTS_HOST, DEFAULT_VTS_PORT, endpoint_url_with};
use crate::{VTubeClient, VTubeConfig};

pub const VTUBE_CREDENTIAL_ID: &str = "vtube:default";

fn default_host() -> String {
    DEFAULT_VTS_HOST.to_owned()
}

fn default_port() -> u16 {
    DEFAULT_VTS_PORT
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VTubeCredentials {
    #[serde(serialize_with = "Secret::serialize_exposed")]
    pub token: Secret,
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    secure: bool,
}

impl VTubeCredentials {
    pub(crate) fn saved_token(&self) -> Option<&Secret> {
        Some(&self.token).filter(|token| !token.expose().is_empty())
    }
}

pub async fn store(
    creds: &dyn CredentialsRepo,
    token: &str,
    host: &str,
    port: u16,
    secure: bool,
) -> Result<(), StorageError> {
    let bundle = serde_json::json!({
        "token": token,
        "host": host,
        "port": port,
        "secure": secure,
    });
    creds
        .store(&CredentialId::new(VTUBE_CREDENTIAL_ID), &bundle.to_string())
        .await
}

pub async fn load(creds: &dyn CredentialsRepo) -> Result<Option<VTubeCredentials>, StorageError> {
    let Some(json) = creds.load(&CredentialId::new(VTUBE_CREDENTIAL_ID)).await? else {
        return Ok(None);
    };
    let parsed: VTubeCredentials = serde_json::from_str(&json)?;
    Ok(Some(parsed))
}

pub async fn load_and_connect(
    creds: &dyn CredentialsRepo,
    publisher: Arc<dyn EventPublisher>,
    creds_arc: Arc<dyn CredentialsRepo>,
) -> Result<Arc<VTubeClient>, VTubeError> {
    let stored = load(creds)
        .await?
        .filter(|stored| stored.saved_token().is_some())
        .ok_or(VTubeError::NotStored)?;
    let cfg = VTubeConfig {
        endpoint: endpoint_url_with(&stored.host, stored.port, stored.secure),
        ..VTubeConfig::default()
    };
    Ok(Arc::new(VTubeClient::connect(cfg, publisher, creds_arc)))
}

pub(crate) async fn forget_token(creds: &dyn CredentialsRepo) -> Result<(), StorageError> {
    let Some(saved) = load(creds).await? else {
        return Ok(());
    };
    store(creds, "", &saved.host, saved.port, saved.secure).await
}

pub async fn clear(creds: &dyn CredentialsRepo) -> Result<bool, StorageError> {
    creds.delete(&CredentialId::new(VTUBE_CREDENTIAL_ID)).await
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::client::tests::{CapturingPublisher, MemoryCredentials};

    const SAVED_BUNDLE: &str =
        r#"{"token":"tok-abc123","host":"192.0.2.50","port":9123,"secure":false}"#;

    mod load {
        use super::*;

        #[test]
        fn defaults_to_vts_loopback_when_endpoint_missing() {
            let stored = r#"{"token":"tok-abc123","api_version":"1.0"}"#;

            let creds: VTubeCredentials = serde_json::from_str(stored).unwrap();

            assert_eq!((creds.host.as_str(), creds.port), ("127.0.0.1", 8001));
        }

        #[tokio::test]
        async fn ignores_legacy_api_version_field() {
            let repo = Arc::new(MemoryCredentials::default());
            repo.store(
                &CredentialId::new(VTUBE_CREDENTIAL_ID),
                r#"{"token":"tok-abc123","api_version":"1.0","host":"192.0.2.50","port":9123,"secure":false}"#,
            )
            .await
            .unwrap();

            let loaded = load(&*repo).await.unwrap().expect("a stored bundle");

            assert_eq!((loaded.host.as_str(), loaded.port), ("192.0.2.50", 9123));
        }
    }

    mod load_and_connect {
        use super::*;

        #[rstest]
        #[case::secure(true, "wss://203.0.113.7:9123/")]
        #[case::insecure(false, "ws://203.0.113.7:9123/")]
        #[tokio::test]
        async fn dials_stored_endpoint(#[case] secure: bool, #[case] expected: &str) {
            let repo = Arc::new(MemoryCredentials::default());
            store(&*repo, "tok", "203.0.113.7", 9123, secure)
                .await
                .unwrap();

            let client = load_and_connect(&*repo, CapturingPublisher::shared(), repo.clone())
                .await
                .unwrap();

            assert_eq!(client.config.endpoint, expected);
        }

        #[tokio::test]
        async fn dials_plain_websocket_when_secure_flag_missing() {
            let repo = Arc::new(MemoryCredentials::default());
            repo.put(
                VTUBE_CREDENTIAL_ID,
                r#"{"token":"tok","api_version":"1.0","host":"203.0.113.7","port":9123}"#,
            );

            let client = load_and_connect(&*repo, CapturingPublisher::shared(), repo.clone())
                .await
                .unwrap();

            assert_eq!(client.config.endpoint, "ws://203.0.113.7:9123/");
        }

        #[tokio::test]
        async fn returns_not_stored_when_token_empty() {
            let repo = Arc::new(MemoryCredentials::default());
            store(&*repo, "", "192.0.2.50", 9123, false).await.unwrap();

            let outcome =
                load_and_connect(&*repo, CapturingPublisher::shared(), repo.clone()).await;

            assert!(matches!(outcome, Err(VTubeError::NotStored)));
        }
    }

    mod store {
        use super::*;

        #[tokio::test]
        async fn round_trips_custom_endpoint_through_load() {
            let repo = Arc::new(MemoryCredentials::default());

            store(&*repo, "tok-xyz", "192.168.1.50", 9123, false)
                .await
                .unwrap();
            let back = load(&*repo).await.unwrap().unwrap();

            assert_eq!(
                (back.token.expose(), back.host.as_str(), back.port),
                ("tok-xyz", "192.168.1.50", 9123)
            );
        }

        #[rstest]
        #[case::secure(true)]
        #[case::insecure(false)]
        #[tokio::test]
        async fn round_trips_secure_flag_through_load(#[case] secure: bool) {
            let repo = Arc::new(MemoryCredentials::default());

            store(&*repo, "tok", "192.0.2.50", 9123, secure)
                .await
                .unwrap();

            assert_eq!(load(&*repo).await.unwrap().unwrap().secure, secure);
        }

        #[tokio::test]
        async fn writes_saved_bundle_format() {
            let repo = Arc::new(MemoryCredentials::default());

            store(&*repo, "tok-abc123", "192.0.2.50", 9123, false)
                .await
                .unwrap();

            let written = repo.stored(VTUBE_CREDENTIAL_ID).expect("a stored bundle");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&written).unwrap(),
                serde_json::from_str::<serde_json::Value>(SAVED_BUNDLE).unwrap()
            );
        }
    }

    mod forget_token {
        use super::*;

        #[rstest]
        #[case::plain(false)]
        #[case::secure(true)]
        #[tokio::test]
        async fn clears_token_keeping_saved_endpoint(#[case] secure: bool) {
            let repo = MemoryCredentials::default();
            store(&repo, "tok-forget", "192.0.2.50", 9123, secure)
                .await
                .unwrap();

            forget_token(&repo).await.unwrap();

            let saved = load(&repo).await.unwrap().expect("a stored bundle");
            assert_eq!(
                (
                    saved.token.expose(),
                    saved.host.as_str(),
                    saved.port,
                    saved.secure
                ),
                ("", "192.0.2.50", 9123, secure)
            );
        }
    }

    #[test]
    fn debug_omits_token() {
        let creds = VTubeCredentials {
            token: Secret::new("super-secret-vtube-token"),
            host: "127.0.0.1".into(),
            port: 8001,
            secure: false,
        };

        assert!(!format!("{creds:?}").contains("super-secret-vtube-token"));
    }
}
