use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use arc_swap::ArcSwap;
use subtle::ConstantTimeEq as _;

use forge_types::Secret;

use forge_storage::{
    CredentialId, CredentialsRepo, OVERLAY_TOKEN_PREFIX, SERVER_OVERLAY_TOKEN_CREDENTIAL_ID,
    StorageError,
};

use crate::ServerError;
use crate::access::auth::mask_with_prefix;
use crate::access::minted_secret::{load_or_issue, mint_secret};
use crate::settings;

const OVERLAY_TOKEN_BYTE_LEN: usize = 32;

pub(crate) struct OverlayTokenState {
    token: ArcSwap<Secret>,
    required: AtomicBool,
}

impl OverlayTokenState {
    pub(crate) async fn load(creds: &dyn CredentialsRepo) -> Result<Self, ServerError> {
        let id = CredentialId::new(SERVER_OVERLAY_TOKEN_CREDENTIAL_ID);
        let token = load_or_issue(creds, &id, OVERLAY_TOKEN_PREFIX, generate_overlay_token).await?;
        Ok(Self {
            token: ArcSwap::from_pointee(Secret::new(token)),
            required: AtomicBool::new(settings::HTTP_OVERLAY_REQUIRE_TOKEN.codec().default),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(token: String, required: bool) -> Self {
        Self {
            token: ArcSwap::from_pointee(Secret::new(token)),
            required: AtomicBool::new(required),
        }
    }

    pub(crate) fn verify(&self, candidate: &str) -> bool {
        let current = self.token.load();
        bool::from(current.expose().as_bytes().ct_eq(candidate.as_bytes()))
    }

    pub(crate) fn current(&self) -> Secret {
        self.token.load().as_ref().clone()
    }

    pub(crate) fn required(&self) -> bool {
        self.required.load(Ordering::SeqCst)
    }

    pub(crate) fn set_required(&self, required: bool) {
        self.required.store(required, Ordering::SeqCst);
    }

    pub(crate) async fn stage_rotation(creds: &dyn CredentialsRepo) -> Result<Secret, ServerError> {
        let fresh = Secret::new(generate_overlay_token());
        let id = CredentialId::new(SERVER_OVERLAY_TOKEN_CREDENTIAL_ID);
        creds.store(&id, fresh.expose()).await?;
        Ok(fresh)
    }

    pub(crate) async fn abandon_rotation(
        &self,
        creds: &dyn CredentialsRepo,
    ) -> Result<(), StorageError> {
        let id = CredentialId::new(SERVER_OVERLAY_TOKEN_CREDENTIAL_ID);
        creds.store(&id, self.current().expose()).await
    }

    pub(crate) fn commit_rotation(&self, fresh: Secret) {
        self.token.store(Arc::new(fresh));
    }
}

pub fn generate_overlay_token() -> String {
    format!(
        "{OVERLAY_TOKEN_PREFIX}{}",
        mint_secret::<OVERLAY_TOKEN_BYTE_LEN>()
    )
}

pub fn masked_overlay_token(token: &str) -> String {
    mask_with_prefix(OVERLAY_TOKEN_PREFIX, token)
}

#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use std::sync::Mutex;

    use forge_storage::credentials::MockCredentialsRepo;

    use super::*;
    use crate::test_support::fixtures::MemoryCredentials;

    fn seeded(stored: &str) -> Arc<MemoryCredentials> {
        Arc::new(MemoryCredentials::holding(
            SERVER_OVERLAY_TOKEN_CREDENTIAL_ID,
            stored,
        ))
    }

    #[test]
    fn a_generated_overlay_token_is_prefixed_and_carries_the_full_entropy_url_safe() {
        let token = generate_overlay_token();

        let body = token.strip_prefix(OVERLAY_TOKEN_PREFIX).expect("prefix");
        let decoded = URL_SAFE_NO_PAD.decode(body).expect("url-safe no-pad body");
        assert_eq!(decoded.len(), OVERLAY_TOKEN_BYTE_LEN);
        assert_ne!(token, generate_overlay_token());
    }

    #[tokio::test]
    async fn load_with_nothing_stored_issues_persists_and_requires_a_token() {
        let creds = Arc::new(MemoryCredentials::default());

        let state = OverlayTokenState::load(&*creds).await.expect("load");

        let stored = creds
            .stored(SERVER_OVERLAY_TOKEN_CREDENTIAL_ID)
            .expect("issued token persisted");
        assert!(stored.starts_with(OVERLAY_TOKEN_PREFIX));
        assert!(state.verify(&stored));
        assert!(
            state.required(),
            "an unset setting must leave overlay files gated"
        );
    }

    #[tokio::test]
    async fn load_keeps_a_stored_overlay_token() {
        let creds = seeded("fgo_already-issued");

        let state = OverlayTokenState::load(&*creds).await.expect("load");

        assert_eq!(state.current().expose(), "fgo_already-issued");
    }

    #[tokio::test]
    async fn load_replaces_a_stored_value_that_is_not_an_overlay_token() {
        for foreign in ["fg_bearer-shaped", "unprefixed", ""] {
            let creds = seeded(foreign);

            let state = OverlayTokenState::load(&*creds).await.expect("load");

            let stored = creds
                .stored(SERVER_OVERLAY_TOKEN_CREDENTIAL_ID)
                .expect("replacement persisted");
            assert!(
                stored.starts_with(OVERLAY_TOKEN_PREFIX),
                "stored {foreign:?}"
            );
            assert!(
                !state.verify(foreign),
                "stored {foreign:?} still opens overlay files"
            );
        }
    }

    #[tokio::test]
    async fn load_treats_an_undecryptable_overlay_token_as_absent_and_issues_a_new_one() {
        let mut creds = MockCredentialsRepo::new();
        creds
            .expect_load()
            .returning(|_| Err(StorageError::Decryption));
        let issued = Arc::new(Mutex::new(None));
        let write = Arc::clone(&issued);
        creds.expect_store().times(1).returning(move |_, value| {
            *write.lock().expect("lock") = Some(value.to_owned());
            Ok(())
        });

        let state = OverlayTokenState::load(&creds).await.expect("load");

        let token = issued.lock().expect("lock").clone().expect("issued");
        assert!(state.verify(&token));
    }

    #[tokio::test]
    async fn load_propagates_a_non_decryption_storage_error_and_issues_nothing() {
        let mut creds = MockCredentialsRepo::new();
        creds.expect_load().returning(|_| {
            Err(StorageError::Connection {
                reason: "pool exhausted".into(),
            })
        });
        creds.expect_store().times(0);

        assert!(matches!(
            OverlayTokenState::load(&creds).await,
            Err(ServerError::Storage(StorageError::Connection { .. }))
        ));
    }

    #[test]
    fn verify_admits_only_the_exact_token() {
        let state = OverlayTokenState::for_test("fgo_secretvalue".to_owned(), true);

        assert!(state.verify("fgo_secretvalue"));
        for wrong in [
            "",
            "fgo_",
            "fgo_secretvalu",
            "fgo_secretvalue0",
            "FGO_SECRETVALUE",
            "fgo_secretvalue ",
            "fgo_secretvaluf",
        ] {
            assert!(!state.verify(wrong), "candidate {wrong:?}");
        }
    }

    #[test]
    fn a_masked_overlay_token_keeps_its_prefix_and_tail_but_never_the_body() {
        let token = generate_overlay_token();
        let body = token.strip_prefix(OVERLAY_TOKEN_PREFIX).expect("prefix");

        let masked = masked_overlay_token(&token);

        assert!(
            masked.starts_with(OVERLAY_TOKEN_PREFIX),
            "masked = {masked}"
        );
        assert!(
            masked.ends_with(&token[token.len() - 4..]),
            "masked = {masked}"
        );
        assert!(
            !masked.contains(&body[..body.len() - 4]),
            "masked = {masked}"
        );
    }
}
