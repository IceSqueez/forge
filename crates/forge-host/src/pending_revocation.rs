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
const STAGED_PREFIX: &str = "revocation-staged:";
const FIRST_RETRY_DELAY: Duration = Duration::from_secs(60);
const LONGEST_RETRY_DELAY: Duration = Duration::from_secs(6 * 60 * 60);
const REVOKE_ATTEMPT_BUDGET: Duration = Duration::from_secs(60);

#[async_trait]
pub(crate) trait GrantRevoker: Send + Sync {
    async fn revoke(&self) -> Result<(), PlatformError>;

    async fn discard(&self) -> Result<(), PlatformError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RevocationReach {
    Token,
    WholeGrant,
}

#[derive(Clone)]
pub struct ParkedRevoker {
    pub(crate) revoker: Arc<dyn GrantRevoker>,
    pub(crate) reach: RevocationReach,
}

pub(crate) struct ParkedCredentials {
    inner: Arc<dyn CredentialsRepo>,
}

impl ParkedCredentials {
    pub(crate) fn over(inner: Arc<dyn CredentialsRepo>) -> Self {
        Self { inner }
    }

    pub(crate) fn parked_id(live: &CredentialId) -> CredentialId {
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

fn staged_id(live: &CredentialId) -> CredentialId {
    CredentialId::new(format!("{STAGED_PREFIX}{}", live.as_str()))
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

    pub(crate) fn reach(&self, platform: PlatformId) -> Option<RevocationReach> {
        self.revokers.get(&platform).map(|parked| parked.reach)
    }

    pub(crate) async fn stage(&self, platform: PlatformId) -> Result<(), StorageError> {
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
        self.creds.store(&staged_id(&live), &bundle).await
    }

    pub(crate) async fn promote(&self, platform: PlatformId) -> Result<(), StorageError> {
        let live = CredentialId::new(credential_key(platform));
        let staged = staged_id(&live);
        let Some(bundle) = self.creds.load(&staged).await? else {
            return Ok(());
        };
        self.creds
            .store(&ParkedCredentials::parked_id(&live), &bundle)
            .await?;
        self.creds.delete(&staged).await.map(drop)
    }

    pub(crate) async fn discard_staged(&self, platform: PlatformId) -> Result<(), StorageError> {
        let live = CredentialId::new(credential_key(platform));
        self.creds.delete(&staged_id(&live)).await.map(drop)
    }

    pub(crate) async fn recover_staged(&self) {
        let mut queued = false;
        for platform in self.revokers.keys() {
            match self.recover_staged_for(*platform).await {
                Ok(promoted) => queued |= promoted,
                Err(error) => tracing::error!(
                    platform = platform.as_str(),
                    %error,
                    "grant left staged by an interrupted sign-out not recovered"
                ),
            }
        }
        if queued {
            self.attempt_now();
        }
    }

    async fn recover_staged_for(&self, platform: PlatformId) -> Result<bool, StorageError> {
        let live = CredentialId::new(credential_key(platform));
        let staged = staged_id(&live);
        let Some(bundle) = self.creds.load(&staged).await? else {
            return Ok(false);
        };
        if self.creds.load(&live).await?.as_deref() == Some(bundle.as_str()) {
            self.creds.delete(&staged).await?;
            return Ok(false);
        }
        tracing::info!(
            platform = platform.as_str(),
            "grant of an interrupted sign-out queued for revocation"
        );
        self.promote(platform).await?;
        Ok(true)
    }

    pub(crate) fn attempt_now(&self) {
        self.attempt_now.notify_one();
    }

    pub(crate) fn spawn_retries(self) {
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

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_storage::has_credentials_for;
    use forge_storage::test_support::MemoryCredentials;
    use futures_util::FutureExt;
    use tokio::time::Instant;

    use super::*;

    const BUNDLE: &str = "{\"access_token\":\"live\"}";
    const NEWER_BUNDLE: &str = "{\"access_token\":\"newer\"}";
    const HANG_GUARD: Duration = Duration::from_secs(30);
    const PAUSED_HANG_GUARD: Duration = Duration::from_secs(24 * 60 * 60);

    struct ScriptedRevoker {
        parked: ParkedCredentials,
        live: CredentialId,
        failures_left: AtomicUsize,
        attempts: Mutex<Vec<Instant>>,
        attempted: Notify,
        discards: AtomicUsize,
        discarded: Notify,
    }

    impl ScriptedRevoker {
        fn over(
            creds: &Arc<MemoryCredentials>,
            platform: PlatformId,
            failures: usize,
        ) -> Arc<Self> {
            Arc::new(Self {
                parked: ParkedCredentials::over(Arc::clone(creds) as Arc<dyn CredentialsRepo>),
                live: live_id(platform),
                failures_left: AtomicUsize::new(failures),
                attempts: Mutex::new(Vec::new()),
                attempted: Notify::new(),
                discards: AtomicUsize::new(0),
                discarded: Notify::new(),
            })
        }

        fn attempts(&self) -> Vec<Instant> {
            self.attempts.lock().unwrap().clone()
        }

        async fn until_attempts(&self, count: usize, guard: Duration) {
            tokio::time::timeout(guard, async {
                while self.attempts().len() < count {
                    self.attempted.notified().await;
                }
            })
            .await
            .unwrap();
        }

        async fn until_discards(&self, count: usize) {
            tokio::time::timeout(HANG_GUARD, async {
                while self.discards.load(Ordering::SeqCst) < count {
                    self.discarded.notified().await;
                }
            })
            .await
            .unwrap();
        }
    }

    #[async_trait]
    impl GrantRevoker for ScriptedRevoker {
        async fn revoke(&self) -> Result<(), PlatformError> {
            self.attempts.lock().unwrap().push(Instant::now());
            self.attempted.notify_one();
            let failing = self
                .failures_left
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                })
                .is_ok();
            if failing {
                Err(PlatformError::Network {
                    reason: "revocation endpoint unreachable".to_owned(),
                })
            } else {
                Ok(())
            }
        }

        async fn discard(&self) -> Result<(), PlatformError> {
            let deleted = self.parked.delete(&self.live).await.map(drop).map_err(|e| {
                PlatformError::Storage {
                    reason: e.to_string(),
                }
            });
            self.discards.fetch_add(1, Ordering::SeqCst);
            self.discarded.notify_one();
            deleted
        }
    }

    pub(crate) fn nudged(revocations: &PendingRevocations) -> bool {
        revocations.attempt_now.notified().now_or_never().is_some()
    }

    fn live_id(platform: PlatformId) -> CredentialId {
        CredentialId::new(credential_key(platform))
    }

    fn parked_key(platform: PlatformId) -> String {
        ParkedCredentials::parked_id(&live_id(platform)).0
    }

    fn pending(
        creds: &Arc<MemoryCredentials>,
        platform: PlatformId,
        reach: RevocationReach,
        revoker: &Arc<ScriptedRevoker>,
    ) -> PendingRevocations {
        PendingRevocations::new(
            Arc::clone(creds) as Arc<dyn CredentialsRepo>,
            HashMap::from([(
                platform,
                ParkedRevoker {
                    revoker: Arc::clone(revoker) as Arc<dyn GrantRevoker>,
                    reach,
                },
            )]),
        )
    }

    pub(crate) fn staged_key(platform: PlatformId) -> String {
        staged_id(&live_id(platform)).0
    }

    fn holding_parked(platform: PlatformId) -> Arc<MemoryCredentials> {
        Arc::new(MemoryCredentials::holding(&parked_key(platform), BUNDLE))
    }

    fn holding_staged(platform: PlatformId, live: Option<&str>) -> Arc<MemoryCredentials> {
        let creds = Arc::new(MemoryCredentials::holding(&staged_key(platform), BUNDLE));
        if let Some(live) = live {
            creds.put(credential_key(platform), live);
        }
        creds
    }

    struct UnreadableFor {
        inner: Arc<MemoryCredentials>,
        unreadable: String,
    }

    #[async_trait]
    impl CredentialsRepo for UnreadableFor {
        async fn store(&self, id: &CredentialId, plaintext: &str) -> Result<(), StorageError> {
            self.inner.store(id, plaintext).await
        }
        async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
            if id.as_str() == self.unreadable {
                return Err(StorageError::Decryption);
            }
            self.inner.load(id).await
        }
        async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
            self.inner.delete(id).await
        }
        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            self.inner.list_ids().await
        }
        async fn last_refresh(
            &self,
            id: &CredentialId,
        ) -> Result<Option<OffsetDateTime>, StorageError> {
            self.inner.last_refresh(id).await
        }
        async fn mark_refreshed(&self, id: &CredentialId) -> Result<(), StorageError> {
            self.inner.mark_refreshed(id).await
        }
    }

    mod stage {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn copies_live_grant_under_staged_id() {
            let live = credential_key(PlatformId::Twitch);
            let creds = Arc::new(MemoryCredentials::holding(live, BUNDLE));
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Twitch, 0);

            pending(&creds, PlatformId::Twitch, RevocationReach::Token, &revoker)
                .stage(PlatformId::Twitch)
                .await
                .unwrap();

            assert_eq!(
                creds.ids(),
                vec![format!("revocation-staged:{live}"), live.to_owned()]
            );
        }

        #[rstest]
        #[case::no_live_grant(false, PlatformId::Twitch)]
        #[case::no_revoker(true, PlatformId::YouTube)]
        #[tokio::test]
        async fn stores_nothing(#[case] signed_in: bool, #[case] wired: PlatformId) {
            let creds = Arc::new(MemoryCredentials::default());
            if signed_in {
                creds.put(credential_key(PlatformId::Twitch), BUNDLE);
            }
            let revoker = ScriptedRevoker::over(&creds, wired, 0);

            pending(&creds, wired, RevocationReach::Token, &revoker)
                .stage(PlatformId::Twitch)
                .await
                .unwrap();

            assert_eq!(creds.stored(&staged_key(PlatformId::Twitch)), None);
        }

        #[tokio::test]
        async fn reports_unreadable_live_grant() {
            let mut failing = forge_storage::credentials::MockCredentialsRepo::new();
            failing
                .expect_load()
                .returning(|_| Err(StorageError::Decryption));
            let creds = Arc::new(MemoryCredentials::default());
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Kick, 0);
            let revocations = PendingRevocations::new(
                Arc::new(failing),
                HashMap::from([(
                    PlatformId::Kick,
                    ParkedRevoker {
                        revoker,
                        reach: RevocationReach::Token,
                    },
                )]),
            );

            let staged = revocations.stage(PlatformId::Kick).await;

            assert!(
                matches!(staged, Err(StorageError::Decryption)),
                "{staged:?}"
            );
        }
    }

    mod promote {
        use super::*;

        #[tokio::test]
        async fn moves_staged_grant_to_revocation_id() {
            let live = credential_key(PlatformId::Twitch);
            let creds = Arc::new(MemoryCredentials::holding(
                &format!("revocation-staged:{live}"),
                BUNDLE,
            ));
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Twitch, 0);

            pending(&creds, PlatformId::Twitch, RevocationReach::Token, &revoker)
                .promote(PlatformId::Twitch)
                .await
                .unwrap();

            assert_eq!(
                (creds.ids(), creds.stored(&format!("revocation:{live}"))),
                (vec![format!("revocation:{live}")], Some(BUNDLE.to_owned()))
            );
        }
    }

    mod settle_parked {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn deletes_grant_after_revocation() {
            let creds = holding_parked(PlatformId::Kick);
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Kick, 0);

            let settled = pending(&creds, PlatformId::Kick, RevocationReach::Token, &revoker)
                .settle_parked()
                .await;

            assert_eq!((settled, creds.ids()), (true, Vec::<String>::new()));
        }

        #[tokio::test]
        async fn keeps_grant_when_revocation_fails() {
            let creds = holding_parked(PlatformId::Kick);
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Kick, 1);

            let settled = pending(&creds, PlatformId::Kick, RevocationReach::Token, &revoker)
                .settle_parked()
                .await;

            assert_eq!(
                (settled, creds.stored(&parked_key(PlatformId::Kick))),
                (false, Some(BUNDLE.to_owned()))
            );
        }

        #[tokio::test]
        async fn skips_revocation_when_nothing_parked() {
            let creds = Arc::new(MemoryCredentials::holding(
                credential_key(PlatformId::Twitch),
                BUNDLE,
            ));
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Twitch, 0);

            let settled = pending(&creds, PlatformId::Twitch, RevocationReach::Token, &revoker)
                .settle_parked()
                .await;

            assert_eq!((settled, revoker.attempts().len()), (true, 0));
        }

        #[tokio::test]
        async fn ignores_staged_grant() {
            let creds = Arc::new(MemoryCredentials::holding(
                &staged_key(PlatformId::Twitch),
                BUNDLE,
            ));
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Twitch, 0);

            let settled = pending(&creds, PlatformId::Twitch, RevocationReach::Token, &revoker)
                .settle_parked()
                .await;

            assert_eq!(
                (settled, revoker.attempts().len(), creds.ids()),
                (true, 0, vec![staged_key(PlatformId::Twitch)])
            );
        }

        #[rstest]
        #[case::whole_grant_skips_revocation(PlatformId::YouTube, RevocationReach::WholeGrant, 0)]
        #[case::token_revokes(PlatformId::Twitch, RevocationReach::Token, 1)]
        #[tokio::test]
        async fn after_new_sign_in_keeps_new_grant(
            #[case] platform: PlatformId,
            #[case] reach: RevocationReach,
            #[case] revocations: usize,
        ) {
            let creds = holding_parked(platform);
            creds.put(credential_key(platform), NEWER_BUNDLE);
            let revoker = ScriptedRevoker::over(&creds, platform, 0);

            let settled = pending(&creds, platform, reach, &revoker)
                .settle_parked()
                .await;

            assert_eq!(
                (
                    settled,
                    revoker.attempts().len(),
                    creds.ids(),
                    creds.stored(credential_key(platform))
                ),
                (
                    true,
                    revocations,
                    vec![credential_key(platform).to_owned()],
                    Some(NEWER_BUNDLE.to_owned())
                )
            );
        }
    }

    mod retries {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn delay_doubles_from_minute_to_six_hours() {
            let creds = holding_parked(PlatformId::Twitch);
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Twitch, usize::MAX);
            pending(&creds, PlatformId::Twitch, RevocationReach::Token, &revoker).spawn_retries();

            revoker.until_attempts(12, PAUSED_HANG_GUARD).await;

            let attempts = revoker.attempts();
            let delays: Vec<u64> = attempts
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).as_secs())
                .take(11)
                .collect();
            assert_eq!(
                delays,
                [
                    60, 120, 240, 480, 960, 1920, 3840, 7680, 15360, 21600, 21600
                ]
            );
        }

        #[tokio::test]
        async fn nudge_retries_before_delay() {
            let creds = holding_parked(PlatformId::Twitch);
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Twitch, 1);
            let revocations = pending(&creds, PlatformId::Twitch, RevocationReach::Token, &revoker);
            revocations.clone().spawn_retries();
            revoker.until_attempts(1, HANG_GUARD).await;

            revocations.attempt_now();
            revoker.until_discards(1).await;

            assert_eq!(
                (
                    revoker.attempts().len(),
                    creds.stored(&parked_key(PlatformId::Twitch))
                ),
                (2, None)
            );
        }

        #[tokio::test]
        async fn nudge_wakes_settled_worker() {
            let creds = holding_parked(PlatformId::Twitch);
            let revoker = ScriptedRevoker::over(&creds, PlatformId::Twitch, 0);
            let revocations = pending(&creds, PlatformId::Twitch, RevocationReach::Token, &revoker);
            revocations.clone().spawn_retries();
            revoker.until_discards(1).await;
            creds.put(&parked_key(PlatformId::Twitch), BUNDLE);

            revocations.attempt_now();
            revoker.until_discards(2).await;

            assert_eq!(
                (
                    revoker.attempts().len(),
                    creds.stored(&parked_key(PlatformId::Twitch))
                ),
                (2, None)
            );
        }
    }

    mod parked_view {
        use super::*;

        #[tokio::test]
        async fn parked_grant_is_not_signed_in() {
            let creds = holding_parked(PlatformId::Twitch);

            let signed_in =
                has_credentials_for(creds.as_ref(), &PlatformId::Twitch.integration_id())
                    .await
                    .unwrap();

            assert!(!signed_in);
        }

        #[tokio::test]
        async fn lists_only_parked_grants_by_live_id() {
            let creds = holding_parked(PlatformId::Kick);
            creds.put(credential_key(PlatformId::Twitch), BUNDLE);

            let listed = ParkedCredentials::over(creds as Arc<dyn CredentialsRepo>)
                .list_ids()
                .await
                .unwrap();

            assert_eq!(listed, vec![live_id(PlatformId::Kick)]);
        }
    }

    mod reach {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::token(PlatformId::Twitch, Some(RevocationReach::Token))]
        #[case::whole_grant(PlatformId::YouTube, Some(RevocationReach::WholeGrant))]
        #[case::unwired(PlatformId::Kick, None)]
        fn returns_wired_reach(
            #[case] platform: PlatformId,
            #[case] expected: Option<RevocationReach>,
        ) {
            let creds = Arc::new(MemoryCredentials::default());
            let revocations = PendingRevocations::new(
                Arc::clone(&creds) as Arc<dyn CredentialsRepo>,
                HashMap::from([
                    (
                        PlatformId::Twitch,
                        ParkedRevoker {
                            revoker: ScriptedRevoker::over(&creds, PlatformId::Twitch, 0),
                            reach: RevocationReach::Token,
                        },
                    ),
                    (
                        PlatformId::YouTube,
                        ParkedRevoker {
                            revoker: ScriptedRevoker::over(&creds, PlatformId::YouTube, 0),
                            reach: RevocationReach::WholeGrant,
                        },
                    ),
                ]),
            );

            assert_eq!(revocations.reach(platform), expected);
        }
    }

    mod recover_staged {
        use super::*;

        fn youtube_revocations(creds: &Arc<MemoryCredentials>) -> PendingRevocations {
            let revoker = ScriptedRevoker::over(creds, PlatformId::YouTube, 0);
            pending(creds, PlatformId::YouTube, RevocationReach::Token, &revoker)
        }

        fn unreadable_twitch_copy(creds: &Arc<MemoryCredentials>) -> PendingRevocations {
            let revoker = ScriptedRevoker::over(creds, PlatformId::YouTube, 0);
            let parked = |platform| {
                (
                    platform,
                    ParkedRevoker {
                        revoker: Arc::clone(&revoker) as Arc<dyn GrantRevoker>,
                        reach: RevocationReach::Token,
                    },
                )
            };
            PendingRevocations::new(
                Arc::new(UnreadableFor {
                    inner: Arc::clone(creds),
                    unreadable: staged_key(PlatformId::Twitch),
                }),
                HashMap::from([parked(PlatformId::Twitch), parked(PlatformId::YouTube)]),
            )
        }

        #[tokio::test]
        async fn queues_orphan_nudging_worker() {
            let creds = holding_staged(PlatformId::YouTube, None);
            let revocations = youtube_revocations(&creds);

            revocations.recover_staged().await;

            assert_eq!(
                (
                    creds.ids(),
                    creds.stored(&parked_key(PlatformId::YouTube)),
                    nudged(&revocations)
                ),
                (
                    vec![parked_key(PlatformId::YouTube)],
                    Some(BUNDLE.to_owned()),
                    true
                )
            );
        }

        #[tokio::test]
        async fn drops_copy_of_live_grant() {
            let creds = holding_staged(PlatformId::YouTube, Some(BUNDLE));
            let revocations = youtube_revocations(&creds);

            revocations.recover_staged().await;

            assert_eq!(
                (
                    creds.ids(),
                    creds.stored(credential_key(PlatformId::YouTube)),
                    nudged(&revocations)
                ),
                (
                    vec![credential_key(PlatformId::YouTube).to_owned()],
                    Some(BUNDLE.to_owned()),
                    false
                )
            );
        }

        #[tokio::test]
        async fn queues_grant_replaced_by_new_sign_in() {
            let creds = holding_staged(PlatformId::YouTube, Some(NEWER_BUNDLE));
            let revocations = youtube_revocations(&creds);

            revocations.recover_staged().await;

            assert_eq!(
                creds.stored(&parked_key(PlatformId::YouTube)),
                Some(BUNDLE.to_owned())
            );
        }

        #[tokio::test]
        async fn leaves_unwired_platform_copy() {
            let creds = holding_staged(PlatformId::Kick, None);
            let revocations = youtube_revocations(&creds);

            revocations.recover_staged().await;

            assert_eq!(
                (creds.ids(), nudged(&revocations)),
                (vec![staged_key(PlatformId::Kick)], false)
            );
        }

        #[tokio::test]
        async fn does_not_nudge_without_staged_copies() {
            let creds = Arc::new(MemoryCredentials::holding(
                credential_key(PlatformId::YouTube),
                BUNDLE,
            ));
            let revocations = youtube_revocations(&creds);

            revocations.recover_staged().await;

            assert_eq!(
                (creds.ids(), nudged(&revocations)),
                (vec![credential_key(PlatformId::YouTube).to_owned()], false)
            );
        }

        #[tokio::test]
        async fn unreadable_copy_does_not_block_other_platforms() {
            let creds = holding_staged(PlatformId::Twitch, None);
            creds.put(&staged_key(PlatformId::YouTube), BUNDLE);
            let revocations = unreadable_twitch_copy(&creds);

            revocations.recover_staged().await;

            let mut expected = vec![
                parked_key(PlatformId::YouTube),
                staged_key(PlatformId::Twitch),
            ];
            expected.sort();
            assert_eq!((creds.ids(), nudged(&revocations)), (expected, true));
        }

        #[tokio::test]
        async fn unreadable_copy_alone_does_not_nudge() {
            let creds = holding_staged(PlatformId::Twitch, None);
            let revocations = unreadable_twitch_copy(&creds);

            revocations.recover_staged().await;

            assert_eq!(
                (creds.ids(), nudged(&revocations)),
                (vec![staged_key(PlatformId::Twitch)], false)
            );
        }
    }
}
