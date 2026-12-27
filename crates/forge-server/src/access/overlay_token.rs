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
    use rstest::rstest;

    use super::*;
    use crate::test_support::fixtures::MemoryCredentials;

    mod generate {
        use super::*;

        #[test]
        fn body_is_url_safe_full_entropy_after_prefix() {
            let token = generate_overlay_token();

            let body = token.strip_prefix(OVERLAY_TOKEN_PREFIX).expect("prefix");
            let decoded = URL_SAFE_NO_PAD.decode(body).expect("url-safe no-pad body");
            assert_eq!(decoded.len(), OVERLAY_TOKEN_BYTE_LEN);
        }

        #[test]
        fn successive_tokens_differ() {
            assert_ne!(generate_overlay_token(), generate_overlay_token());
        }
    }

    mod load {
        use super::*;

        #[tokio::test]
        async fn replaces_bearer_shaped_stored_value() {
            let creds = Arc::new(MemoryCredentials::holding(
                SERVER_OVERLAY_TOKEN_CREDENTIAL_ID,
                "fg_bearer-shaped",
            ));

            let state = OverlayTokenState::load(&*creds).await.expect("load");

            assert!(!state.verify("fg_bearer-shaped"));
        }

        #[tokio::test]
        async fn requires_token_when_setting_is_unset() {
            let creds = Arc::new(MemoryCredentials::default());

            let state = OverlayTokenState::load(&*creds).await.expect("load");

            assert!(state.required());
        }
    }

    mod verify {
        use super::*;

        async fn holding_secret_value() -> OverlayTokenState {
            let creds =
                MemoryCredentials::holding(SERVER_OVERLAY_TOKEN_CREDENTIAL_ID, "fgo_secretvalue");
            OverlayTokenState::load(&creds).await.expect("load")
        }

        #[tokio::test]
        async fn admits_exact_token() {
            let state = holding_secret_value().await;

            assert!(state.verify("fgo_secretvalue"));
        }

        #[rstest]
        #[case::empty("")]
        #[case::prefix_only("fgo_")]
        #[case::truncated("fgo_secretvalu")]
        #[case::extended("fgo_secretvalue0")]
        #[case::uppercase("FGO_SECRETVALUE")]
        #[case::trailing_space("fgo_secretvalue ")]
        #[case::one_char_off("fgo_secretvaluf")]
        #[tokio::test]
        async fn refuses_near_miss(#[case] candidate: &str) {
            let state = holding_secret_value().await;

            assert!(!state.verify(candidate));
        }
    }

    mod mask {
        use super::*;

        #[test]
        fn keeps_overlay_prefix_and_tail_only() {
            let masked = masked_overlay_token("fgo_secretvalue9c4a");

            assert!(
                masked.starts_with(OVERLAY_TOKEN_PREFIX)
                    && masked.ends_with("9c4a")
                    && !masked.contains("secretvalue"),
                "masked = {masked}"
            );
        }
    }
}
