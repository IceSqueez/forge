use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use subtle::ConstantTimeEq as _;
use tokio::sync::{RwLock, watch};

use forge_storage::{CredentialId, CredentialsRepo};
use forge_types::Secret;

use crate::ServerError;
use crate::access::minted_secret::{load_or_issue, mint_secret};
use crate::access::overlay_token::OverlayTokenState;

const TOKEN_BYTE_LEN: usize = 64;
const TOKEN_PREFIX: &str = "fg_";

pub(crate) struct AuthState {
    bearer_token: Arc<RwLock<Secret>>,
    token_generation: AtomicU64,
    reads_required: AtomicBool,
    lan_exposed: AtomicBool,
    policy_changed: watch::Sender<()>,
    overlay_token: OverlayTokenState,
}

impl AuthState {
    pub(crate) async fn load(
        auth_required_for_reads: bool,
        creds: &dyn CredentialsRepo,
    ) -> Result<Arc<Self>, ServerError> {
        let id = CredentialId::new(forge_storage::SERVER_BEARER_CREDENTIAL_ID);
        let token = load_or_issue(creds, &id, TOKEN_PREFIX, generate_token).await?;
        let overlay_token = OverlayTokenState::load(creds).await?;
        Ok(Arc::new(Self::with_tokens(
            token,
            overlay_token,
            auth_required_for_reads,
        )))
    }

    fn with_tokens(
        token: String,
        overlay_token: OverlayTokenState,
        auth_required_for_reads: bool,
    ) -> Self {
        let (policy_changed, _) = watch::channel(());
        Self {
            bearer_token: Arc::new(RwLock::new(Secret::new(token))),
            token_generation: AtomicU64::new(0),
            reads_required: AtomicBool::new(auth_required_for_reads),
            lan_exposed: AtomicBool::new(false),
            policy_changed,
            overlay_token,
        }
    }

    pub(crate) fn overlay_token(&self) -> &OverlayTokenState {
        &self.overlay_token
    }

    pub(crate) async fn regenerate(
        &self,
        creds: &dyn CredentialsRepo,
    ) -> Result<Secret, ServerError> {
        let new_token = Secret::new(generate_token());
        let id = CredentialId::new(forge_storage::SERVER_BEARER_CREDENTIAL_ID);
        creds.store(&id, new_token.expose()).await?;
        {
            let mut current = self.bearer_token.write().await;
            *current = new_token.clone();
            self.token_generation.fetch_add(1, Ordering::SeqCst);
        }
        self.policy_changed.send_replace(());
        Ok(new_token)
    }

    pub(crate) async fn current_token(&self) -> Secret {
        self.bearer_token.read().await.clone()
    }

    pub(crate) async fn verify(&self, candidate: &str) -> bool {
        self.verify_generation(candidate).await.is_some()
    }

    pub(crate) async fn verify_generation(&self, candidate: &str) -> Option<u64> {
        let current = self.bearer_token.read().await;
        let generation = self.token_generation.load(Ordering::SeqCst);
        bool::from(current.expose().as_bytes().ct_eq(candidate.as_bytes())).then_some(generation)
    }

    pub(crate) fn token_generation(&self) -> u64 {
        self.token_generation.load(Ordering::SeqCst)
    }

    pub(crate) fn reads_required(&self) -> bool {
        self.reads_required.load(Ordering::SeqCst) || self.lan_exposed.load(Ordering::SeqCst)
    }

    pub(crate) fn set_reads_required(&self, required: bool) {
        let before = self.reads_required();
        self.reads_required.store(required, Ordering::SeqCst);
        if before != self.reads_required() {
            self.policy_changed.send_replace(());
        }
    }

    pub(crate) fn set_lan_exposed(&self, exposed: bool) {
        let before = self.reads_required();
        self.lan_exposed.store(exposed, Ordering::SeqCst);
        if before != self.reads_required() {
            self.policy_changed.send_replace(());
        }
    }

    pub(crate) fn policy_changes(&self) -> watch::Receiver<()> {
        self.policy_changed.subscribe()
    }

    pub(crate) fn admits_session(
        &self,
        bearer_generation: Option<u64>,
        overlay_session: bool,
    ) -> bool {
        match bearer_generation {
            Some(generation) => generation == self.token_generation(),
            None => overlay_session || !self.reads_required(),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(auth_required_for_reads: bool, token: impl Into<String>) -> Arc<Self> {
        Arc::new(Self::with_tokens(
            token.into(),
            OverlayTokenState::for_test(
                crate::access::overlay_token::generate_overlay_token(),
                false,
            ),
            auth_required_for_reads,
        ))
    }
}

const MASKED_TAIL_LEN: usize = 4;
const EMPTY_TOKEN_PLACEHOLDER: &str = "-";
const MASKED_BODY: &str = "•••••";

pub fn masked_token(token: &str) -> String {
    mask_with_prefix(TOKEN_PREFIX, token)
}

pub(crate) fn mask_with_prefix(prefix: &str, token: &str) -> String {
    if token.is_empty() {
        return EMPTY_TOKEN_PLACEHOLDER.to_owned();
    }
    let tail_start = token
        .char_indices()
        .rev()
        .nth(MASKED_TAIL_LEN - 1)
        .map_or(0, |(index, _)| index);
    let tail = &token[tail_start..];
    format!("{prefix}{MASKED_BODY}{tail}")
}

pub fn generate_token() -> String {
    format!("{TOKEN_PREFIX}{}", mint_secret::<TOKEN_BYTE_LEN>())
}

#[cfg(test)]
mod tests {
    use forge_storage::SERVER_BEARER_CREDENTIAL_ID;
    use forge_storage::credentials::MockCredentialsRepo;

    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use rstest::rstest;

    use super::{
        AuthState, MASKED_BODY, TOKEN_BYTE_LEN, TOKEN_PREFIX, generate_token, masked_token,
    };
    use crate::test_support::fixtures::bearer_creds;

    const FIRST_TOKEN: &str = "fg_first-token";

    mod token {
        use super::*;

        #[test]
        fn generated_body_is_url_safe_full_entropy_after_prefix() {
            let token = generate_token();

            let body = token.strip_prefix(TOKEN_PREFIX).expect("prefix");
            let decoded = URL_SAFE_NO_PAD.decode(body).expect("url-safe no-pad body");
            assert_eq!(decoded.len(), TOKEN_BYTE_LEN);
        }
    }

    mod load {
        use super::*;

        #[tokio::test]
        async fn replaces_unprefixed_stored_bearer() {
            let creds = bearer_creds("legacy-unprefixed");

            let auth = AuthState::load(false, &*creds).await.expect("load");

            let persisted = creds
                .stored(SERVER_BEARER_CREDENTIAL_ID)
                .expect("persisted");
            assert!(persisted.starts_with(TOKEN_PREFIX));
            assert!(auth.verify(&persisted).await);
        }
    }

    mod regenerate {
        use super::*;

        #[tokio::test]
        async fn retires_previous_token() {
            let creds = bearer_creds(FIRST_TOKEN);
            let auth = AuthState::load(false, &*creds).await.expect("load");

            auth.regenerate(&*creds).await.expect("regenerate");

            assert!(!auth.verify(FIRST_TOKEN).await);
        }

        #[tokio::test]
        async fn persists_new_token_for_next_load() {
            let creds = bearer_creds(FIRST_TOKEN);
            let auth = AuthState::load(false, &*creds).await.expect("load");

            let regenerated = auth.regenerate(&*creds).await.expect("regenerate");

            let reloaded = AuthState::load(false, &*creds).await.expect("reload");
            assert!(reloaded.verify(regenerated.expose()).await);
        }
    }

    mod session {
        use super::*;

        #[derive(Clone, Copy)]
        enum Bearer {
            Current,
            Rotated,
            Anonymous,
        }

        #[rstest]
        #[case::current_bearer(false, Bearer::Current, false, true)]
        #[case::current_bearer_reads_closed(true, Bearer::Current, false, true)]
        #[case::rotated_bearer(false, Bearer::Rotated, false, false)]
        #[case::rotated_bearer_with_overlay(false, Bearer::Rotated, true, false)]
        #[case::anonymous_reads_open(false, Bearer::Anonymous, false, true)]
        #[case::anonymous_reads_closed(true, Bearer::Anonymous, false, false)]
        #[case::overlay_reads_closed(true, Bearer::Anonymous, true, true)]
        #[tokio::test]
        async fn admits_live_session(
            #[case] reads_required: bool,
            #[case] bearer: Bearer,
            #[case] overlay: bool,
            #[case] admitted: bool,
        ) {
            let auth = AuthState::for_test(false, FIRST_TOKEN);
            let rotated = auth.token_generation();
            let mut creds = MockCredentialsRepo::new();
            creds.expect_store().returning(|_, _| Ok(()));
            auth.regenerate(&creds).await.expect("regenerate");
            auth.set_reads_required(reads_required);
            let generation = match bearer {
                Bearer::Current => Some(auth.token_generation()),
                Bearer::Rotated => Some(rotated),
                Bearer::Anonymous => None,
            };

            assert_eq!(auth.admits_session(generation, overlay), admitted);
        }
    }

    mod mask {
        use super::*;

        #[rstest]
        #[case::ascii("fg_supersecretvalue9c4a", "9c4a")]
        #[case::multibyte("префікс-тікт", "тікт")]
        fn hides_all_but_last_four_characters(#[case] token: &str, #[case] tail: &str) {
            assert_eq!(
                masked_token(token),
                format!("{TOKEN_PREFIX}{MASKED_BODY}{tail}")
            );
        }

        #[test]
        fn uses_given_prefix() {
            assert_eq!(
                super::super::mask_with_prefix("pre_", "abcdefgh"),
                format!("pre_{MASKED_BODY}efgh")
            );
        }

        #[rstest]
        #[case::one("a")]
        #[case::three("abc")]
        #[case::four("abcd")]
        fn keeps_short_token_whole(#[case] token: &str) {
            assert_eq!(
                masked_token(token),
                format!("{TOKEN_PREFIX}{MASKED_BODY}{token}")
            );
        }

        #[test]
        fn renders_placeholder_for_empty_token() {
            assert_eq!(masked_token(""), "-");
        }
    }
}
