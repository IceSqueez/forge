use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use forge_storage::{CredentialId, CredentialsRepo};
use rand::Rng as _;

use crate::ServerError;

pub(crate) fn mint_secret<const BYTE_LEN: usize>() -> String {
    let mut bytes = [0u8; BYTE_LEN];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) async fn load_or_issue(
    creds: &dyn CredentialsRepo,
    id: &CredentialId,
    prefix: &str,
    issue: fn() -> String,
) -> Result<String, ServerError> {
    let stored = match creds.load(id).await {
        Ok(stored) => stored,
        Err(e) if e.stored_secret_unrecoverable() => {
            tracing::warn!(
                prefix,
                "stored token cannot be decrypted with the current credentials key; issuing a new token"
            );
            None
        }
        Err(e) => return Err(e.into()),
    };
    if let Some(token) = stored.filter(|t| t.starts_with(prefix)) {
        return Ok(token);
    }
    tracing::info!(prefix, "no usable stored token; issuing a new token");
    let token = issue();
    creds.store(id, &token).await?;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use forge_storage::StorageError;
    use forge_storage::credentials::MockCredentialsRepo;
    use rstest::rstest;

    use super::*;
    use crate::test_support::fixtures::MemoryCredentials;

    const ID: &str = "test:secret";
    const PREFIX: &str = "pre_";

    fn issue() -> String {
        "pre_issued".to_owned()
    }

    fn id() -> CredentialId {
        CredentialId::new(ID)
    }

    mod load_or_issue {
        use super::*;

        #[tokio::test]
        async fn keeps_stored_prefixed_secret_without_writing() {
            let creds = MemoryCredentials::holding(ID, "pre_stored");

            let secret = load_or_issue(&creds, &id(), PREFIX, issue)
                .await
                .expect("load");

            assert_eq!(secret, "pre_stored");
            assert!(creds.writes_to(ID).is_empty());
        }

        #[rstest]
        #[case::other_prefix("fg_other")]
        #[case::unprefixed("unprefixed")]
        #[case::empty("")]
        #[tokio::test]
        async fn replaces_stored_value_without_prefix(#[case] stored: &str) {
            let creds = MemoryCredentials::holding(ID, stored);

            let secret = load_or_issue(&creds, &id(), PREFIX, issue)
                .await
                .expect("load");

            assert_eq!(secret, issue());
        }

        #[tokio::test]
        async fn issues_and_persists_secret_when_absent() {
            let creds = MemoryCredentials::default();

            let secret = load_or_issue(&creds, &id(), PREFIX, issue)
                .await
                .expect("load");

            assert_eq!(creds.writes_to(ID), [secret]);
        }

        #[tokio::test]
        async fn issues_secret_when_stored_one_is_undecryptable() {
            let mut creds = MockCredentialsRepo::new();
            creds
                .expect_load()
                .returning(|_| Err(StorageError::Decryption));
            creds
                .expect_store()
                .withf(|_, value| value == "pre_issued")
                .times(1)
                .returning(|_, _| Ok(()));

            let secret = load_or_issue(&creds, &id(), PREFIX, issue)
                .await
                .expect("load");

            assert_eq!(secret, "pre_issued");
        }

        #[tokio::test]
        async fn propagates_other_storage_error_without_issuing() {
            let mut creds = MockCredentialsRepo::new();
            creds.expect_load().returning(|_| {
                Err(StorageError::Connection {
                    reason: "pool exhausted".into(),
                })
            });
            creds.expect_store().times(0);

            let result = load_or_issue(&creds, &id(), PREFIX, issue).await;

            assert!(matches!(
                result,
                Err(ServerError::Storage(StorageError::Connection { .. }))
            ));
        }
    }
}
