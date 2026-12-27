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

    #[test]
    fn a_bundle_saved_without_an_endpoint_loads_against_the_vts_loopback_defaults() {
        let stored = r#"{"token":"tok-abc123","api_version":"1.0"}"#;

        let creds: VTubeCredentials = serde_json::from_str(stored).unwrap();

        assert_eq!(creds.token.expose(), "tok-abc123");
        assert_eq!(creds.host, "127.0.0.1");
        assert_eq!(creds.port, 8001);
    }

    #[tokio::test]
    async fn a_bundle_saved_before_the_secure_flag_existed_dials_plain_websocket() {
        let repo = Arc::new(MemoryCredentials::default());
        repo.put(
            VTUBE_CREDENTIAL_ID,
            r#"{"token":"tok","api_version":"1.0","host":"203.0.113.7","port":9123}"#,
        );
        let publisher = CapturingPublisher::shared();

        let client = load_and_connect(&*repo, publisher.clone(), repo.clone())
            .await
            .unwrap();

        assert_eq!(client.config.endpoint, "ws://203.0.113.7:9123/");
    }

    #[tokio::test]
    async fn a_custom_endpoint_survives_a_store_then_load_cycle() {
        let repo = Arc::new(MemoryCredentials::default());

        store(&*repo, "tok-xyz", "192.168.1.50", 9123, false)
            .await
            .unwrap();
        let back = load(&*repo).await.unwrap().unwrap();

        assert_eq!(back.token.expose(), "tok-xyz");
        assert_eq!(back.host, "192.168.1.50");
        assert_eq!(back.port, 9123);
    }

    #[tokio::test]
    async fn the_secure_flag_survives_a_store_then_load_cycle_in_both_states() {
        for secure in [true, false] {
            let repo = Arc::new(MemoryCredentials::default());

            store(&*repo, "tok", "192.0.2.50", 9123, secure)
                .await
                .unwrap();

            assert_eq!(load(&*repo).await.unwrap().unwrap().secure, secure);
        }
    }

    #[tokio::test]
    async fn load_and_connect_dials_the_stored_endpoint_and_scheme() {
        for (label, input, expected) in [
            (
                "a_stored_secure_endpoint_is_redialed_over_tls",
                true,
                "wss://203.0.113.7:9123/",
            ),
            (
                "load_and_connect_dials_the_stored_endpoint_not_the_compiled_in_default",
                false,
                "ws://203.0.113.7:9123/",
            ),
        ] {
            let repo = Arc::new(MemoryCredentials::default());
            store(&*repo, "tok", "203.0.113.7", 9123, input)
                .await
                .unwrap();
            let publisher = CapturingPublisher::shared();

            let client = load_and_connect(&*repo, publisher.clone(), repo.clone())
                .await
                .unwrap();

            assert_eq!(client.config.endpoint, expected, "{label}");
        }
    }

    #[rstest]
    #[case::plain(false)]
    #[case::secure(true)]
    #[tokio::test]
    async fn forget_token_keeps_saved_endpoint(#[case] secure: bool) {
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

    #[tokio::test]
    async fn load_and_connect_reports_not_stored_when_token_is_empty() {
        let repo = Arc::new(MemoryCredentials::default());
        store(&*repo, "", "192.0.2.50", 9123, false).await.unwrap();

        let outcome = load_and_connect(&*repo, CapturingPublisher::shared(), repo.clone()).await;

        assert!(matches!(outcome, Err(VTubeError::NotStored)));
    }

    #[test]
    fn debug_redacts_token() {
        let creds = VTubeCredentials {
            token: Secret::new("super-secret-vtube-token"),
            host: "127.0.0.1".into(),
            port: 8001,
            secure: false,
        };

        let s = format!("{creds:?}");

        assert!(!s.contains("super-secret-vtube-token"), "Debug leaked: {s}");
    }

    const SAVED_BUNDLE: &str =
        r#"{"token":"tok-abc123","host":"192.0.2.50","port":9123,"secure":false}"#;

    #[test]
    fn a_saved_bundle_saves_back_byte_identical() {
        let loaded: VTubeCredentials = serde_json::from_str(SAVED_BUNDLE).unwrap();

        assert_eq!(serde_json::to_string(&loaded).unwrap(), SAVED_BUNDLE);
    }

    #[tokio::test]
    async fn store_writes_the_saved_bundle_document() {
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

    #[tokio::test]
    async fn a_bundle_saved_with_an_api_version_still_loads() {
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
