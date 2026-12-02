use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_platform_core::PlatformError;
use forge_storage::{CredentialId, CredentialsRepo, StorageError};
use forge_types::PlatformId;
use time::OffsetDateTime;
use tokio::sync::Notify;

use crate::platform_credentials::credential_key;

const PARKED_PREFIX: &str = "revocation:";
const FIRST_RETRY_DELAY: Duration = Duration::from_secs(60);
const LONGEST_RETRY_DELAY: Duration = Duration::from_secs(6 * 60 * 60);
const REVOKE_ATTEMPT_BUDGET: Duration = Duration::from_secs(60);

#[async_trait]
pub trait GrantRevoker: Send + Sync {
    async fn revoke(&self) -> Result<(), PlatformError>;

    async fn discard(&self) -> Result<(), PlatformError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevocationReach {
    Token,
    WholeGrant,
}

#[derive(Clone)]
pub struct ParkedRevoker {
    pub revoker: Arc<dyn GrantRevoker>,
    pub reach: RevocationReach,
}

pub struct ParkedCredentials {
    inner: Arc<dyn CredentialsRepo>,
}

impl ParkedCredentials {
    pub fn over(inner: Arc<dyn CredentialsRepo>) -> Self {
        Self { inner }
    }

    pub fn parked_id(live: &CredentialId) -> CredentialId {
        CredentialId::new(format!("{PARKED_PREFIX}{}", live.as_str()))
    }
}

#[async_trait]
impl CredentialsRepo for ParkedCredentials {
    async fn store(&self, id: &CredentialId, plaintext_bundle: &str) -> Result<(), StorageError> {
        self.inner
            .store(&Self::parked_id(id), plaintext_bundle)
            .await
    }

    async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
        self.inner.load(&Self::parked_id(id)).await
    }

    async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
        self.inner.delete(&Self::parked_id(id)).await
    }

    async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
        Ok(self
            .inner
            .list_ids()
            .await?
            .into_iter()
            .filter_map(|id| {
                id.as_str()
                    .strip_prefix(PARKED_PREFIX)
                    .map(CredentialId::new)
            })
            .collect())
    }

    async fn last_refresh(
        &self,
        id: &CredentialId,
    ) -> Result<Option<OffsetDateTime>, StorageError> {
        self.inner.last_refresh(&Self::parked_id(id)).await
    }

    async fn mark_refreshed(&self, id: &CredentialId) -> Result<(), StorageError> {
        self.inner.mark_refreshed(&Self::parked_id(id)).await
    }
}

#[derive(Clone)]
pub struct PendingRevocations {
    creds: Arc<dyn CredentialsRepo>,
    revokers: Arc<HashMap<PlatformId, ParkedRevoker>>,
    attempt_now: Arc<Notify>,
}

impl PendingRevocations {
    pub fn new(
        creds: Arc<dyn CredentialsRepo>,
        revokers: HashMap<PlatformId, ParkedRevoker>,
    ) -> Self {
        Self {
            creds,
            revokers: Arc::new(revokers),
            attempt_now: Arc::new(Notify::new()),
        }
    }

    pub async fn park(&self, platform: PlatformId) -> Result<(), StorageError> {
        if !self.revokers.contains_key(&platform) {
            tracing::warn!(
                platform = platform.as_str(),
                "no revoker wired; signing out without revoking the grant"
            );
            return Ok(());
        }
        let live = CredentialId::new(credential_key(platform));
        let Some(bundle) = self.creds.load(&live).await? else {
            return Ok(());
        };
        self.creds
            .store(&ParkedCredentials::parked_id(&live), &bundle)
            .await
    }

    pub fn attempt_now(&self) {
        self.attempt_now.notify_one();
    }

    pub fn spawn_retries(self) {
        tokio::spawn(async move {
            let mut delay = FIRST_RETRY_DELAY;
            loop {
                if self.settle_parked().await {
                    delay = FIRST_RETRY_DELAY;
                    self.attempt_now.notified().await;
                    continue;
                }
                tokio::select! {
                    () = tokio::time::sleep(delay) => {}
                    () = self.attempt_now.notified() => {}
                }
                delay = delay.saturating_mul(2).min(LONGEST_RETRY_DELAY);
            }
        });
    }

    async fn settle_parked(&self) -> bool {
        let mut settled = true;
        for (platform, parked) in self.revokers.iter() {
            match self.settle(*platform, parked).await {
                Ok(true) => {}
                Ok(false) => settled = false,
                Err(error) => {
                    tracing::warn!(
                        platform = platform.as_str(),
                        %error,
                        "pending grant revocation unreadable"
                    );
                    settled = false;
                }
            }
        }
        settled
    }

    async fn settle(
        &self,
        platform: PlatformId,
        parked: &ParkedRevoker,
    ) -> Result<bool, StorageError> {
        let live = CredentialId::new(credential_key(platform));
        if self
            .creds
            .load(&ParkedCredentials::parked_id(&live))
            .await?
            .is_none()
        {
            return Ok(true);
        }
        let signed_in_again = self.creds.load(&live).await?.is_some();
        if !(parked.reach == RevocationReach::WholeGrant && signed_in_again) {
            match tokio::time::timeout(REVOKE_ATTEMPT_BUDGET, parked.revoker.revoke()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return Ok(false),
                Err(_) => {
                    tracing::warn!(platform = platform.as_str(), "grant revocation timed out");
                    return Ok(false);
                }
            }
        }
        match parked.revoker.discard().await {
            Ok(()) => {
                tracing::info!(
                    platform = platform.as_str(),
                    "pending grant revocation settled"
                );
                Ok(true)
            }
            Err(error) => {
                tracing::warn!(
                    platform = platform.as_str(),
                    error = %error,
                    "settled grant could not be discarded"
                );
                Ok(false)
            }
        }
    }
}
