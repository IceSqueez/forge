use std::time::SystemTime;

use forge_storage::{CredentialId, CredentialsRepo, StorageError};
use forge_types::OAuthToken;
use serde::{Deserialize, Serialize};

use crate::auth::TwitchAuthBundle;

pub const TWITCH_CREDENTIAL_ID: &str = "twitch:broadcaster";
pub(crate) const TWITCH_BOT_CREDENTIAL_ID: &str = "twitch:bot";

#[derive(Debug, Clone)]
pub struct StoredCredential {
    pub access_token: OAuthToken,
    pub refresh_token: Option<OAuthToken>,
    pub user_id: String,
    pub login: String,
    pub expires_at: Option<SystemTime>,
}

#[derive(Serialize, Deserialize)]
struct CredentialRow {
    access_token: String,
    #[serde(default)]
    expires_at_unix: Option<serde_json::Number>,
    #[serde(default)]
    login: String,
    #[serde(default)]
    refresh_token: Option<String>,
    user_id: String,
}

pub(crate) async fn store_at(
    creds: &dyn CredentialsRepo,
    credential_id: &str,
    auth: &TwitchAuthBundle,
) -> Result<(), StorageError> {
    let stored = StoredCredential {
        access_token: auth.access_token.clone(),
        refresh_token: auth.refresh_token.clone(),
        user_id: auth.user_info.id.clone(),
        login: auth.user_info.login.clone(),
        expires_at: auth.expires_at,
    };
    store_credential_at(creds, credential_id, &stored).await
}

#[cfg(any(test, feature = "test-support"))]
pub async fn store_credential(
    creds: &dyn CredentialsRepo,
    cred: &StoredCredential,
) -> Result<(), StorageError> {
    store_credential_at(creds, TWITCH_CREDENTIAL_ID, cred).await
}

pub(crate) async fn store_credential_at(
    creds: &dyn CredentialsRepo,
    credential_id: &str,
    cred: &StoredCredential,
) -> Result<(), StorageError> {
    let row = CredentialRow {
        access_token: cred.access_token.expose().to_owned(),
        expires_at_unix: cred
            .expires_at
            .and_then(|t| {
                t.duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
            })
            .map(serde_json::Number::from),
        login: cred.login.clone(),
        refresh_token: cred.refresh_token.as_ref().map(|t| t.expose().to_owned()),
        user_id: cred.user_id.clone(),
    };
    let bundle = serde_json::to_string(&row)?;
    creds
        .store(&CredentialId::new(credential_id), &bundle)
        .await
}

pub async fn load(creds: &dyn CredentialsRepo) -> Result<Option<StoredCredential>, StorageError> {
    load_at(creds, TWITCH_CREDENTIAL_ID).await
}

pub(crate) async fn load_at(
    creds: &dyn CredentialsRepo,
    credential_id: &str,
) -> Result<Option<StoredCredential>, StorageError> {
    let Some(json) = creds.load(&CredentialId::new(credential_id)).await? else {
        return Ok(None);
    };
    let row: CredentialRow = serde_json::from_str(&json)?;
    let expires_at = row
        .expires_at_unix
        .and_then(|number| number.as_i64())
        .and_then(|secs| u64::try_from(secs).ok())
        .filter(|secs| *secs > 0)
        .and_then(|secs| std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(secs)));
    Ok(Some(StoredCredential {
        access_token: OAuthToken::new(row.access_token),
        refresh_token: row.refresh_token.map(OAuthToken::new),
        user_id: row.user_id,
        login: row.login,
        expires_at,
    }))
}

#[cfg(test)]
mod tests {
    use forge_storage::test_support::MemoryCredentials;

    use forge_storage::{CredentialId, CredentialsRepo};

    use super::*;

    fn cred_with_refresh(refresh: Option<&str>) -> StoredCredential {
        StoredCredential {
            access_token: OAuthToken::new("access_token_value"),
            refresh_token: refresh.map(|s| OAuthToken::new(s.to_owned())),
            user_id: "user_42".to_owned(),
            login: "streamer".to_owned(),
            expires_at: Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(9_999_999_999)),
        }
    }

    const SAVED_BUNDLE: &str = r#"{"access_token":"saved-access","refresh_token":"saved-refresh","user_id":"4242","login":"streamer","expires_at_unix":1790000000}"#;

    fn holding_expiry(expires: &str) -> MemoryCredentials {
        let json = format!(
            r#"{{"access_token":"at","user_id":"u1","login":"x","expires_at_unix":{expires}}}"#
        );
        MemoryCredentials::holding(TWITCH_CREDENTIAL_ID, &json)
    }

    mod debug {
        use super::*;

        #[test]
        fn omits_access_and_refresh_tokens() {
            let debug = format!("{:?}", cred_with_refresh(Some("DEADBEEF_REFRESH_SECRET")));

            assert!(
                !debug.contains("access_token_value") && !debug.contains("DEADBEEF_REFRESH_SECRET"),
                "token leaked: {debug}"
            );
        }
    }

    mod saved_bundle {
        use super::*;

        #[tokio::test]
        async fn loads_saved_tokens() {
            let repo = MemoryCredentials::holding(TWITCH_CREDENTIAL_ID, SAVED_BUNDLE);

            let loaded = load(&repo).await.unwrap().expect("a saved credential");

            assert_eq!(
                (
                    loaded.access_token.expose(),
                    loaded.refresh_token.as_ref().map(OAuthToken::expose)
                ),
                ("saved-access", Some("saved-refresh"))
            );
        }

        #[tokio::test]
        async fn stores_back_same_document_it_loaded() {
            let repo = MemoryCredentials::holding(TWITCH_CREDENTIAL_ID, SAVED_BUNDLE);
            let loaded = load(&repo).await.unwrap().expect("a saved credential");

            store_credential(&repo, &loaded).await.unwrap();

            let written = repo
                .load(&CredentialId::new(TWITCH_CREDENTIAL_ID))
                .await
                .unwrap()
                .expect("a stored bundle");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&written).unwrap(),
                serde_json::from_str::<serde_json::Value>(SAVED_BUNDLE).unwrap()
            );
        }
    }

    mod round_trip {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::present(Some("rt_secret_value"))]
        #[case::absent(None)]
        #[tokio::test]
        async fn keeps_refresh_token(#[case] refresh: Option<&str>) {
            let repo = MemoryCredentials::default();

            store_credential(&repo, &cred_with_refresh(refresh))
                .await
                .unwrap();
            let loaded = load(&repo).await.unwrap().unwrap();

            assert_eq!(
                loaded.refresh_token.as_ref().map(OAuthToken::expose),
                refresh
            );
        }
    }

    mod load {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::key_absent(
            r#"{"access_token":"at","user_id":"u1","login":"x","expires_at_unix":9999999999}"#
        )]
        #[case::null(r#"{"access_token":"at","refresh_token":null,"user_id":"u1","login":"x","expires_at_unix":9999999999}"#)]
        #[tokio::test]
        async fn reads_missing_refresh_token_as_none(#[case] json: &str) {
            let repo = MemoryCredentials::holding(TWITCH_CREDENTIAL_ID, json);

            let loaded = load(&repo).await.unwrap().unwrap();

            assert!(loaded.refresh_token.is_none());
        }

        #[rstest]
        #[case::zero("0")]
        #[case::negative("-1")]
        #[case::past_i64("18446744073709551615")]
        #[case::fractional("1.5")]
        #[tokio::test]
        async fn reads_unreal_expiry_as_none(#[case] expires: &str) {
            let repo = holding_expiry(expires);

            let loaded = load(&repo).await.unwrap().unwrap();

            assert!(loaded.expires_at.is_none());
        }

        #[tokio::test]
        async fn accepts_largest_stored_expiry() {
            let repo = holding_expiry(&i64::MAX.to_string());

            assert!(load(&repo).await.unwrap().is_some());
        }

        #[tokio::test]
        async fn returns_none_without_row() {
            let repo = MemoryCredentials::default();

            assert!(load(&repo).await.unwrap().is_none());
        }
    }
}
