use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_audience_state::FollowKnowledgeHandle;
use forge_integration_lifecycle::IntegrationSupervisor;
use forge_platform_core::{
    BuiltinControl, ControlFailure, PlatformError, credential_storage_error,
};
use forge_storage::{
    CredentialId, CredentialsRepo, DataProvider, PendingSignOut, PlatformDataErasure as ErasedRows,
    SettingsRepo, StorageError, clear_sign_out_intent, move_sign_out_instant, pending_sign_outs,
    record_sign_out_credentials_forgotten, record_sign_out_intent, sign_out_credentials_forgotten,
};
use forge_types::{IntegrationId, PlatformId};
use futures_util::future::BoxFuture;
use time::OffsetDateTime;

use crate::integrations::{BuiltinObject, ObsInstallSeed, VTubeInstallSeed};
use crate::pending_revocation::{PendingRevocations, RevocationReach};
use crate::platform_credentials::{PlatformCredentialManagers, credential_key};

const PERSIST_PUBLISHED_BUDGET: Duration = Duration::from_secs(10);
const STORED_ERASURE_BUDGET: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignOutOutcome {
    Disconnected,
    StillConnected,
    DataErasurePending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StoredErasure {
    Done,
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DataOnSignOut {
    Erased,
    AgesOut,
}

impl DataOnSignOut {
    fn of(platform: PlatformId) -> Self {
        match platform {
            PlatformId::YouTube => Self::Erased,
            PlatformId::Twitch | PlatformId::Kick => Self::AgesOut,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignedOutGrant {
    Forgotten,
    ReplacedBySignIn,
    StillStored,
}

async fn forget_then_disconnect<F, T, E>(
    forget: F,
    control: Option<Arc<dyn BuiltinControl>>,
) -> Result<SignOutOutcome, E>
where
    F: Future<Output = Result<T, E>>,
{
    forget.await?;
    let Some(control) = control else {
        return Ok(SignOutOutcome::Disconnected);
    };
    Ok(match control.disconnect().await {
        Ok(()) | Err(ControlFailure::NotConnected) => SignOutOutcome::Disconnected,
        Err(err) => {
            tracing::warn!(error = %err, "integration disconnect after sign-out failed");
            SignOutOutcome::StillConnected
        }
    })
}

type ForgetCredentials =
    Arc<dyn Fn() -> BoxFuture<'static, Result<(), PlatformError>> + Send + Sync>;
type ReleaseLiveObject = Arc<dyn Fn() + Send + Sync>;
type GrantStoredAt =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Option<OffsetDateTime>, StorageError>> + Send + Sync>;

#[derive(Clone)]
enum Teardown {
    DisconnectThenRelease(ReleaseLiveObject),
    RebuildSlot {
        grant_stored_at: GrantStoredAt,
        data: DataOnSignOut,
    },
}

#[derive(Clone)]
pub struct SignOutRoute {
    forget: ForgetCredentials,
    teardown: Teardown,
}

impl SignOutRoute {
    fn erases_data(&self) -> bool {
        matches!(
            self.teardown,
            Teardown::RebuildSlot {
                data: DataOnSignOut::Erased,
                ..
            }
        )
    }

    pub fn platform(
        platform: PlatformId,
        managers: PlatformCredentialManagers,
        unmanaged: Arc<dyn CredentialsRepo>,
    ) -> Self {
        let grants = Arc::clone(&unmanaged);
        Self {
            forget: Arc::new(move || {
                let managers = managers.clone();
                let unmanaged = Arc::clone(&unmanaged);
                Box::pin(async move { managers.forget(platform, unmanaged.as_ref()).await })
            }),
            teardown: Teardown::RebuildSlot {
                grant_stored_at: Arc::new(move || {
                    let grants = Arc::clone(&grants);
                    Box::pin(async move {
                        grants
                            .last_refresh(&CredentialId::new(credential_key(platform)))
                            .await
                    })
                }),
                data: DataOnSignOut::of(platform),
            },
        }
    }

    pub fn obs(creds: Arc<dyn CredentialsRepo>, seed: ObsInstallSeed) -> Self {
        Self {
            forget: Arc::new(move || {
                let creds = Arc::clone(&creds);
                Box::pin(async move {
                    forge_obs::credentials::clear(creds.as_ref())
                        .await
                        .map(drop)
                        .map_err(|e| storage_failure(&forge_obs::OBS_INTEGRATION.id, e))
                })
            }),
            teardown: Teardown::DisconnectThenRelease(Arc::new(move || seed.clear())),
        }
    }

    pub fn vtube(creds: Arc<dyn CredentialsRepo>, seed: VTubeInstallSeed) -> Self {
        Self {
            forget: Arc::new(move || {
                let creds = Arc::clone(&creds);
                Box::pin(async move {
                    forge_vtube::credentials::clear(creds.as_ref())
                        .await
                        .map(drop)
                        .map_err(|e| storage_failure(&forge_vtube::VTUBE_INTEGRATION.id, e))
                })
            }),
            teardown: Teardown::DisconnectThenRelease(Arc::new(move || seed.clear())),
        }
    }
}

fn storage_failure(id: &IntegrationId, error: StorageError) -> PlatformError {
    credential_storage_error(id.as_str(), error.stored_secret_unrecoverable(), error)
}

#[async_trait]
pub trait SlotRebuild: Send + Sync {
    async fn rebuild(&self, id: &IntegrationId);
}

#[async_trait]
impl SlotRebuild for IntegrationSupervisor<BuiltinObject> {
    async fn rebuild(&self, id: &IntegrationId) {
        if let Some(slot) = self.slot(id) {
            slot.rebuild().await;
        }
    }
}

#[async_trait]
pub trait PlatformDataErasure: Send + Sync {
    async fn erase(&self, platform: PlatformId, recorded_before: OffsetDateTime);
}

#[async_trait]
impl PlatformDataErasure for FollowKnowledgeHandle {
    async fn erase(&self, platform: PlatformId, recorded_before: OffsetDateTime) {
        self.clear_platform(platform, recorded_before).await;
    }
}

#[async_trait]
pub trait PublishedEventsPersistence: Send + Sync {
    async fn persist_published(&self);
}

#[async_trait]
pub trait StoredPlatformData: Send + Sync {
    async fn erase(
        &self,
        platform: PlatformId,
        recorded_before: OffsetDateTime,
    ) -> Result<ErasedRows, StorageError>;
}

pub(crate) struct ProviderPlatformData(pub Arc<dyn DataProvider>);

#[async_trait]
impl StoredPlatformData for ProviderPlatformData {
    async fn erase(
        &self,
        platform: PlatformId,
        recorded_before: OffsetDateTime,
    ) -> Result<ErasedRows, StorageError> {
        self.0.erase_platform_data(platform, recorded_before).await
    }
}

pub struct SignOutErasure {
    pub intents: Arc<dyn SettingsRepo>,
    pub revocations: PendingRevocations,
    pub published: Arc<dyn PublishedEventsPersistence>,
    pub stored: Arc<dyn StoredPlatformData>,
    pub in_memory: Vec<Arc<dyn PlatformDataErasure>>,
}

impl SignOutErasure {
    async fn begin(&self, platform: PlatformId) -> Result<(), StorageError> {
        record_sign_out_intent(self.intents.as_ref(), platform, OffsetDateTime::now_utc()).await?;
        self.stage_grants(platform).await;
        Ok(())
    }

    fn revokes_replaced_grant(&self, platform: PlatformId) -> bool {
        self.revocations.reach(platform) != Some(RevocationReach::WholeGrant)
    }

    async fn stage_grants(&self, platform: PlatformId) {
        if let Err(error) = self.revocations.stage(platform).await {
            tracing::error!(
                platform = platform.as_str(),
                %error,
                "grant could not be kept for revocation; signing out without revoking it"
            );
        }
    }

    async fn forget_sealing_grants(
        &self,
        platform: PlatformId,
        forget: impl Future<Output = Result<(), PlatformError>>,
    ) -> Result<(), PlatformError> {
        if let Err(error) = forget.await {
            if let Err(staged) = self.revocations.discard_staged(platform).await {
                tracing::error!(
                    platform = platform.as_str(),
                    error = %staged,
                    "staged grant copy not discarded after a failed sign-out"
                );
            }
            return Err(error);
        }
        if let Err(error) = self.revocations.promote(platform).await {
            tracing::error!(
                platform = platform.as_str(),
                %error,
                "grant could not be queued for revocation; signing out without revoking it"
            );
        }
        self.revocations.attempt_now();
        Ok(())
    }

    async fn forget_for_sign_out(
        &self,
        platform: PlatformId,
        forget: impl Future<Output = Result<(), PlatformError>>,
    ) -> Result<(), PlatformError> {
        match self.forget_sealing_grants(platform, forget).await {
            Ok(()) => {
                self.mark_credentials_forgotten(platform).await;
                Ok(())
            }
            Err(error) => {
                if let Err(cleared) = clear_sign_out_intent(self.intents.as_ref(), platform).await {
                    tracing::warn!(
                        platform = platform.as_str(),
                        error = %cleared,
                        "intent of a failed sign-out not cleared"
                    );
                }
                Err(error)
            }
        }
    }

    async fn mark_credentials_forgotten(&self, platform: PlatformId) {
        if let Err(error) =
            record_sign_out_credentials_forgotten(self.intents.as_ref(), platform).await
        {
            tracing::info!(
                platform = platform.as_str(),
                %error,
                "sign-out progress not recorded; the next start judges the stored credentials by age"
            );
        }
    }

    async fn signed_out_grant(
        &self,
        pending: PendingSignOut,
        grant_stored_at: &GrantStoredAt,
    ) -> Option<SignedOutGrant> {
        let platform = pending.platform;
        match sign_out_credentials_forgotten(self.intents.as_ref(), platform).await {
            Ok(true) => return Some(SignedOutGrant::Forgotten),
            Ok(false) => {}
            Err(error) => tracing::info!(
                platform = platform.as_str(),
                %error,
                "interrupted sign-out progress unreadable; judging the stored credentials by age"
            ),
        }
        match grant_stored_at().await {
            Ok(None) => Some(SignedOutGrant::Forgotten),
            Ok(Some(stored_at)) if stored_at > pending.signed_out_at => {
                Some(SignedOutGrant::ReplacedBySignIn)
            }
            Ok(Some(_)) => Some(SignedOutGrant::StillStored),
            Err(error) => {
                tracing::error!(
                    platform = platform.as_str(),
                    %error,
                    "stored credentials unreadable; interrupted sign-out left for the next start"
                );
                None
            }
        }
    }

    async fn resume(
        &self,
        pending: PendingSignOut,
        forget: &ForgetCredentials,
        grant_stored_at: &GrantStoredAt,
    ) {
        let platform = pending.platform;
        match self.signed_out_grant(pending, grant_stored_at).await {
            None => {}
            Some(SignedOutGrant::Forgotten) => {
                self.erase_recorded_before(platform, pending.signed_out_at)
                    .await;
            }
            Some(SignedOutGrant::ReplacedBySignIn) => {
                tracing::info!(
                    platform = platform.as_str(),
                    "credentials stored after the sign-out are kept; erasing only older data"
                );
                self.erase_recorded_before(platform, pending.signed_out_at)
                    .await;
            }
            Some(SignedOutGrant::StillStored) => {
                self.stage_grants(platform).await;
                if let Err(error) = self.forget_sealing_grants(platform, forget()).await {
                    tracing::error!(
                        platform = platform.as_str(),
                        %error,
                        "interrupted sign-out could not forget credentials"
                    );
                    return;
                }
                self.mark_credentials_forgotten(platform).await;
                self.erase(platform).await;
            }
        }
    }

    async fn erase(&self, platform: PlatformId) -> StoredErasure {
        if tokio::time::timeout(PERSIST_PUBLISHED_BUDGET, self.published.persist_published())
            .await
            .is_err()
        {
            tracing::warn!(
                platform = platform.as_str(),
                "published events not persisted before erasure"
            );
        }
        let signed_out_at = OffsetDateTime::now_utc();
        if let Err(error) =
            move_sign_out_instant(self.intents.as_ref(), platform, signed_out_at).await
        {
            tracing::warn!(
                platform = platform.as_str(),
                %error,
                "sign-out instant not moved past the persisted session"
            );
        }
        self.erase_recorded_before(platform, signed_out_at).await
    }

    async fn erase_recorded_before(
        &self,
        platform: PlatformId,
        recorded_before: OffsetDateTime,
    ) -> StoredErasure {
        let stored = match tokio::time::timeout(
            STORED_ERASURE_BUDGET,
            self.stored.erase(platform, recorded_before),
        )
        .await
        {
            Ok(Ok(erased)) => {
                tracing::info!(
                    platform = platform.as_str(),
                    rows = erased.total_rows(),
                    "stored platform data erased"
                );
                StoredErasure::Done
            }
            Ok(Err(error)) => {
                tracing::error!(platform = platform.as_str(), %error, "stored platform data erasure failed");
                StoredErasure::Deferred
            }
            Err(_) => {
                tracing::error!(
                    platform = platform.as_str(),
                    "stored platform data erasure timed out"
                );
                StoredErasure::Deferred
            }
        };
        for erasure in &self.in_memory {
            erasure.erase(platform, recorded_before).await;
        }
        if stored == StoredErasure::Done
            && let Err(error) = clear_sign_out_intent(self.intents.as_ref(), platform).await
        {
            tracing::warn!(platform = platform.as_str(), %error, "sign-out intent not cleared");
        }
        stored
    }
}

#[derive(Default)]
pub struct SignOutRoutes {
    routes: HashMap<IntegrationId, SignOutRoute>,
}

impl SignOutRoutes {
    pub fn register(&mut self, id: IntegrationId, route: SignOutRoute) {
        self.routes.insert(id, route);
    }

    pub fn over(self, slots: Arc<dyn SlotRebuild>) -> IntegrationSignOut {
        IntegrationSignOut {
            routes: Arc::new(self.routes),
            slots,
            erasure: None,
        }
    }
}

#[derive(Clone)]
pub struct IntegrationSignOut {
    routes: Arc<HashMap<IntegrationId, SignOutRoute>>,
    slots: Arc<dyn SlotRebuild>,
    erasure: Option<Arc<SignOutErasure>>,
}

impl IntegrationSignOut {
    pub fn erasing(self, erasure: SignOutErasure) -> Self {
        Self {
            erasure: Some(Arc::new(erasure)),
            ..self
        }
    }

    pub fn entry(&self, id: &IntegrationId) -> Option<SignOutEntry> {
        self.routes.get(id).map(|route| SignOutEntry {
            id: id.clone(),
            route: route.clone(),
            slots: Arc::clone(&self.slots),
            erasure: self.erasure.clone(),
            erases_data: route.erases_data(),
        })
    }

    pub(crate) async fn resume_pending(&self) {
        let Some(erasure) = &self.erasure else {
            return;
        };
        erasure.revocations.recover_staged().await;
        let pending = match pending_sign_outs(erasure.intents.as_ref()).await {
            Ok(pending) => pending,
            Err(error) => {
                tracing::error!(%error, "pending sign-outs unreadable");
                return;
            }
        };
        for intent in pending {
            let Some(route) = self.routes.get(&intent.platform.integration_id()) else {
                continue;
            };
            let Teardown::RebuildSlot {
                grant_stored_at,
                data: DataOnSignOut::Erased,
            } = &route.teardown
            else {
                continue;
            };
            tracing::info!(
                platform = intent.platform.as_str(),
                "resuming an interrupted sign-out"
            );
            erasure.resume(intent, &route.forget, grant_stored_at).await;
        }
    }
}

pub struct SignOutEntry {
    id: IntegrationId,
    route: SignOutRoute,
    slots: Arc<dyn SlotRebuild>,
    erasure: Option<Arc<SignOutErasure>>,
    erases_data: bool,
}

impl SignOutEntry {
    pub fn keeping_platform_data(self) -> Self {
        Self {
            erases_data: false,
            ..self
        }
    }

    pub fn erases_platform_data(&self) -> bool {
        self.erases_data
    }

    pub async fn run(
        self,
        control: Option<Arc<dyn BuiltinControl>>,
    ) -> Result<SignOutOutcome, PlatformError> {
        let Self {
            id,
            route,
            slots,
            erasure,
            erases_data,
        } = self;
        match route.teardown {
            Teardown::DisconnectThenRelease(release) => {
                let outcome = forget_then_disconnect((route.forget)(), control).await?;
                release();
                Ok(outcome)
            }
            Teardown::RebuildSlot { .. } => {
                let erasing = erasure.zip(PlatformId::from_canonical(id.as_str())).filter(
                    |(erasure, platform)| erases_data || erasure.revokes_replaced_grant(*platform),
                );
                match &erasing {
                    Some((erasure, platform)) if erases_data => erasure
                        .begin(*platform)
                        .await
                        .map_err(|e| storage_failure(&id, e))?,
                    Some((erasure, platform)) => erasure.stage_grants(*platform).await,
                    None => {}
                }
                let outcome = match &erasing {
                    Some((erasure, platform)) if erases_data => {
                        erasure
                            .forget_for_sign_out(*platform, (route.forget)())
                            .await?;
                        SignOutOutcome::Disconnected
                    }
                    Some((erasure, platform)) => {
                        erasure
                            .forget_sealing_grants(*platform, (route.forget)())
                            .await?;
                        SignOutOutcome::Disconnected
                    }
                    None => forget_then_disconnect((route.forget)(), None).await?,
                };
                slots.rebuild(&id).await;
                match &erasing {
                    Some((erasure, platform)) if erases_data => {
                        Ok(match erasure.erase(*platform).await {
                            StoredErasure::Done => outcome,
                            StoredErasure::Deferred => SignOutOutcome::DataErasurePending,
                        })
                    }
                    _ => Ok(outcome),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_platform_core::ControlOutcome;
    use forge_storage::test_support::{MemoryCredentials, MemorySettings};

    use super::*;
    use crate::integrations::BuiltinRegistry;
    use crate::pending_revocation::tests::{nudged, staged_key};
    use crate::pending_revocation::{
        GrantRevoker, ParkedCredentials, ParkedRevoker, RevocationReach,
    };
    use crate::platform_credentials::credential_key;

    type Journal = Arc<Mutex<Vec<&'static str>>>;

    fn io_failure() -> PlatformError {
        PlatformError::Storage {
            reason: "credentials store is read-only".to_owned(),
        }
    }

    struct RecordingControl {
        disconnect_outcome: ControlOutcome,
        disconnects: AtomicUsize,
        journal: Journal,
    }

    impl RecordingControl {
        fn answering(disconnect_outcome: ControlOutcome, journal: &Journal) -> Arc<Self> {
            Arc::new(Self {
                disconnect_outcome,
                disconnects: AtomicUsize::new(0),
                journal: Arc::clone(journal),
            })
        }
    }

    #[async_trait]
    impl BuiltinControl for RecordingControl {
        async fn reconnect(&self) -> ControlOutcome {
            Ok(())
        }
        async fn disconnect(&self) -> ControlOutcome {
            self.disconnects.fetch_add(1, Ordering::SeqCst);
            self.journal.lock().unwrap().push("disconnect");
            self.disconnect_outcome.clone()
        }
        async fn refresh_token(&self) -> ControlOutcome {
            Ok(())
        }
    }

    struct RecordingSlots(Journal);

    #[async_trait]
    impl SlotRebuild for RecordingSlots {
        async fn rebuild(&self, id: &IntegrationId) {
            assert_eq!(id, &subject());
            self.0.lock().unwrap().push("rebuild");
        }
    }

    fn subject() -> IntegrationId {
        IntegrationId::from_static("subject")
    }

    fn scripted_forget(journal: &Journal, deleted: bool) -> ForgetCredentials {
        let journal = Arc::clone(journal);
        Arc::new(move || {
            journal.lock().unwrap().push("forget");
            Box::pin(async move { if deleted { Ok(()) } else { Err(io_failure()) } })
        })
    }

    fn entry_over(route: SignOutRoute, journal: &Journal) -> SignOutEntry {
        let mut routes = SignOutRoutes::default();
        routes.register(subject(), route);
        routes
            .over(Arc::new(RecordingSlots(Arc::clone(journal))))
            .entry(&subject())
            .unwrap()
    }

    fn disconnecting_route(journal: &Journal, deleted: bool) -> SignOutRoute {
        let released = Arc::clone(journal);
        SignOutRoute {
            forget: scripted_forget(journal, deleted),
            teardown: Teardown::DisconnectThenRelease(Arc::new(move || {
                released.lock().unwrap().push("release");
            })),
        }
    }

    fn no_live_grant() -> GrantStoredAt {
        Arc::new(|| Box::pin(async { Ok(None) }))
    }

    fn rebuilding_route(journal: &Journal, deleted: bool) -> SignOutRoute {
        SignOutRoute {
            forget: scripted_forget(journal, deleted),
            teardown: Teardown::RebuildSlot {
                grant_stored_at: no_live_grant(),
                data: DataOnSignOut::Erased,
            },
        }
    }

    struct RecordingErasure {
        journal: Journal,
        erased: Mutex<Vec<PlatformId>>,
    }

    impl RecordingErasure {
        fn on(journal: &Journal) -> Arc<Self> {
            Arc::new(Self {
                journal: Arc::clone(journal),
                erased: Mutex::new(Vec::new()),
            })
        }

        fn erased(&self) -> Vec<PlatformId> {
            self.erased.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl PlatformDataErasure for RecordingErasure {
        async fn erase(&self, platform: PlatformId, _: OffsetDateTime) {
            self.journal.lock().unwrap().push("erase");
            self.erased.lock().unwrap().push(platform);
        }
    }

    struct JournalSlots(Journal);

    #[async_trait]
    impl SlotRebuild for JournalSlots {
        async fn rebuild(&self, _id: &IntegrationId) {
            self.0.lock().unwrap().push("rebuild");
        }
    }

    fn completing_forget(journal: &Journal, deleted: bool) -> ForgetCredentials {
        let journal = Arc::clone(journal);
        Arc::new(move || {
            let journal = Arc::clone(&journal);
            Box::pin(async move {
                tokio::task::yield_now().await;
                if deleted {
                    journal.lock().unwrap().push("forgotten");
                    Ok(())
                } else {
                    Err(io_failure())
                }
            })
        })
    }

    fn quiet_erasure(in_memory: Vec<Arc<dyn PlatformDataErasure>>) -> SignOutErasure {
        SignOutErasure {
            intents: Arc::new(MemorySettings::new()),
            revocations: PendingRevocations::new(
                Arc::new(MemoryCredentials::default()),
                HashMap::new(),
            ),
            published: Arc::new(NothingBuffered),
            stored: Arc::new(NoStoredRows),
            in_memory,
        }
    }

    struct NothingBuffered;

    #[async_trait]
    impl PublishedEventsPersistence for NothingBuffered {
        async fn persist_published(&self) {}
    }

    struct NoStoredRows;

    #[async_trait]
    impl StoredPlatformData for NoStoredRows {
        async fn erase(
            &self,
            _platform: PlatformId,
            _: OffsetDateTime,
        ) -> Result<ErasedRows, StorageError> {
            Ok(ErasedRows::default())
        }
    }

    async fn sign_out_erasing(
        id: IntegrationId,
        route: SignOutRoute,
        journal: &Journal,
        erasure: &Arc<RecordingErasure>,
    ) -> Result<SignOutOutcome, PlatformError> {
        let mut routes = SignOutRoutes::default();
        routes.register(id.clone(), route);
        routes
            .over(Arc::new(JournalSlots(Arc::clone(journal))))
            .erasing(quiet_erasure(vec![
                Arc::clone(erasure) as Arc<dyn PlatformDataErasure>
            ]))
            .entry(&id)
            .unwrap()
            .run(None)
            .await
    }

    fn platform_sign_out() -> IntegrationSignOut {
        let mut routes = SignOutRoutes::default();
        for platform in PlatformId::ALL {
            routes.register(
                platform.integration_id(),
                SignOutRoute::platform(
                    platform,
                    PlatformCredentialManagers::default(),
                    Arc::new(MemoryCredentials::default()),
                ),
            );
        }
        routes.over(Arc::new(JournalSlots(Journal::default())))
    }

    const SIGNED_OUT: PlatformId = PlatformId::YouTube;
    const GRANT: &str = "{\"access_token\":\"live\"}";
    const GRANT_STORED_UNIX_SECS: i64 = 1_000_000_000;
    const SIGNED_OUT_UNIX_SECS: i64 = 1_100_000_000;

    fn grant_stored_at_instant() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(GRANT_STORED_UNIX_SECS).unwrap()
    }

    fn signed_out_at() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(SIGNED_OUT_UNIX_SECS).unwrap()
    }

    type Steps = Arc<Mutex<Vec<String>>>;
    type Instants = Arc<Mutex<Vec<(&'static str, Option<OffsetDateTime>)>>>;

    #[derive(Default)]
    struct CountingRevoker {
        revokes: AtomicUsize,
    }

    #[async_trait]
    impl GrantRevoker for CountingRevoker {
        async fn revoke(&self) -> Result<(), PlatformError> {
            self.revokes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn discard(&self) -> Result<(), PlatformError> {
            Ok(())
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum GrantAge {
        StoredAt(OffsetDateTime),
        Unreadable,
    }

    #[derive(Clone)]
    struct Pipeline {
        platform: PlatformId,
        steps: Steps,
        settings: MemorySettings,
        creds: Arc<MemoryCredentials>,
        revoker: Arc<CountingRevoker>,
        revocations: PendingRevocations,
        grant_age: Arc<Mutex<GrantAge>>,
        bounds: Instants,
        intents_seen: Instants,
    }

    impl Pipeline {
        fn signed_in() -> Self {
            Self::signed_in_on(SIGNED_OUT, Some(RevocationReach::Token))
        }

        fn signed_in_revoking(reach: Option<RevocationReach>) -> Self {
            Self::signed_in_on(SIGNED_OUT, reach)
        }

        fn signed_in_on(platform: PlatformId, reach: Option<RevocationReach>) -> Self {
            let creds = Arc::new(MemoryCredentials::holding(credential_key(platform), GRANT));
            let revoker = Arc::new(CountingRevoker::default());
            let revokers = reach
                .map(|reach| {
                    (
                        platform,
                        ParkedRevoker {
                            revoker: Arc::clone(&revoker) as Arc<dyn GrantRevoker>,
                            reach,
                        },
                    )
                })
                .into_iter()
                .collect();
            let revocations =
                PendingRevocations::new(Arc::clone(&creds) as Arc<dyn CredentialsRepo>, revokers);
            Self {
                platform,
                steps: Steps::default(),
                settings: MemorySettings::new(),
                creds,
                revoker,
                revocations,
                grant_age: Arc::new(Mutex::new(GrantAge::StoredAt(grant_stored_at_instant()))),
                bounds: Instants::default(),
                intents_seen: Instants::default(),
            }
        }

        fn note(&self, step: String) {
            self.steps.lock().unwrap().push(step);
        }

        fn steps(&self) -> Vec<String> {
            self.steps.lock().unwrap().clone()
        }

        fn bounds(&self) -> Vec<(&'static str, Option<OffsetDateTime>)> {
            self.bounds.lock().unwrap().clone()
        }

        fn intents_seen(&self) -> Vec<(&'static str, Option<OffsetDateTime>)> {
            self.intents_seen.lock().unwrap().clone()
        }

        fn grant_aged(&self, age: GrantAge) {
            *self.grant_age.lock().unwrap() = age;
        }

        async fn pending_instant(&self) -> Option<OffsetDateTime> {
            pending_sign_outs(&self.settings)
                .await
                .unwrap()
                .into_iter()
                .find(|pending| pending.platform == self.platform)
                .map(|pending| pending.signed_out_at)
        }

        async fn see_intent(&self, label: &'static str) {
            let instant = self.pending_instant().await;
            self.intents_seen.lock().unwrap().push((label, instant));
        }

        async fn intent_recorded(&self) -> bool {
            self.pending_instant().await.is_some()
        }

        async fn interrupted_at(&self, signed_out_at: OffsetDateTime) {
            record_sign_out_intent(&self.settings, self.platform, signed_out_at)
                .await
                .unwrap();
        }

        async fn credentials_marked_forgotten(&self) -> bool {
            sign_out_credentials_forgotten(&self.settings, self.platform)
                .await
                .unwrap()
        }

        fn stored_grant(&self) -> Option<String> {
            self.creds.stored(credential_key(self.platform))
        }

        fn parked_grant(&self) -> Option<String> {
            self.creds
                .stored(ParkedCredentials::parked_id(&self.live_id()).as_str())
        }

        fn live_id(&self) -> forge_storage::CredentialId {
            forge_storage::CredentialId::new(credential_key(self.platform))
        }

        fn parked(&self) -> bool {
            self.parked_grant().is_some()
        }

        fn staged(&self) -> bool {
            self.creds.stored(&staged_key(self.platform)).is_some()
        }

        fn signed_in_still(&self) -> bool {
            self.stored_grant().is_some()
        }

        fn forget(&self, succeeds: bool) -> ForgetCredentials {
            let pipeline = self.clone();
            Arc::new(move || {
                let pipeline = pipeline.clone();
                Box::pin(async move {
                    pipeline.see_intent("forget").await;
                    let step = format!(
                        "forget intent={} staged={} parked={} nudged={}",
                        pipeline.intent_recorded().await,
                        pipeline.staged(),
                        pipeline.parked(),
                        nudged(&pipeline.revocations)
                    );
                    pipeline.note(step);
                    if !succeeds {
                        return Err(io_failure());
                    }
                    pipeline.creds.delete(&pipeline.live_id()).await.unwrap();
                    Ok(())
                })
            })
        }

        fn grant_stored_at(&self) -> GrantStoredAt {
            let pipeline = self.clone();
            Arc::new(move || {
                let pipeline = pipeline.clone();
                Box::pin(async move {
                    let age = *pipeline.grant_age.lock().unwrap();
                    match age {
                        GrantAge::StoredAt(at) => Ok(pipeline.signed_in_still().then_some(at)),
                        GrantAge::Unreadable => Err(StorageError::Connection {
                            reason: "credentials store is locked".to_owned(),
                        }),
                    }
                })
            })
        }

        fn sign_out(
            &self,
            forget_succeeds: bool,
            stored_erasure_succeeds: bool,
        ) -> IntegrationSignOut {
            self.sign_out_over(
                Arc::new(self.settings.clone()),
                forget_succeeds,
                stored_erasure_succeeds,
            )
        }

        fn sign_out_over(
            &self,
            intents: Arc<dyn SettingsRepo>,
            forget_succeeds: bool,
            stored_erasure_succeeds: bool,
        ) -> IntegrationSignOut {
            let mut routes = SignOutRoutes::default();
            routes.register(
                self.platform.integration_id(),
                SignOutRoute {
                    forget: self.forget(forget_succeeds),
                    teardown: Teardown::RebuildSlot {
                        grant_stored_at: self.grant_stored_at(),
                        data: DataOnSignOut::of(self.platform),
                    },
                },
            );
            routes
                .over(Arc::new(PipelineRebuild(self.clone())))
                .erasing(SignOutErasure {
                    intents,
                    revocations: self.revocations.clone(),
                    published: Arc::new(PipelinePersist(self.clone())),
                    stored: Arc::new(PipelineStored {
                        pipeline: self.clone(),
                        succeeds: stored_erasure_succeeds,
                    }),
                    in_memory: vec![
                        Arc::new(PipelineMemory(self.clone(), "memory")),
                        Arc::new(PipelineMemory(self.clone(), "erased event")),
                    ],
                })
        }

        async fn resume(&self, forget_succeeds: bool, stored_erasure_succeeds: bool) {
            self.sign_out(forget_succeeds, stored_erasure_succeeds)
                .resume_pending()
                .await;
        }

        async fn reauthorize(
            &self,
            forget_succeeds: bool,
        ) -> Result<SignOutOutcome, PlatformError> {
            self.sign_out(forget_succeeds, true)
                .entry(&self.platform.integration_id())
                .unwrap()
                .keeping_platform_data()
                .run(None)
                .await
        }

        async fn run(
            &self,
            forget_succeeds: bool,
            stored_erasure_succeeds: bool,
        ) -> Result<SignOutOutcome, PlatformError> {
            self.run_over(
                Arc::new(self.settings.clone()),
                forget_succeeds,
                stored_erasure_succeeds,
            )
            .await
        }

        async fn run_over(
            &self,
            intents: Arc<dyn SettingsRepo>,
            forget_succeeds: bool,
            stored_erasure_succeeds: bool,
        ) -> Result<SignOutOutcome, PlatformError> {
            self.sign_out_over(intents, forget_succeeds, stored_erasure_succeeds)
                .entry(&self.platform.integration_id())
                .unwrap()
                .run(None)
                .await
        }
    }

    struct PipelineRebuild(Pipeline);

    #[async_trait]
    impl SlotRebuild for PipelineRebuild {
        async fn rebuild(&self, _id: &IntegrationId) {
            self.0
                .note(format!("rebuild nudged={}", nudged(&self.0.revocations)));
        }
    }

    struct PipelinePersist(Pipeline);

    #[async_trait]
    impl PublishedEventsPersistence for PipelinePersist {
        async fn persist_published(&self) {
            self.0.see_intent("persist").await;
            self.0.note("persist".to_owned());
        }
    }

    struct PipelineStored {
        pipeline: Pipeline,
        succeeds: bool,
    }

    #[async_trait]
    impl StoredPlatformData for PipelineStored {
        async fn erase(
            &self,
            platform: PlatformId,
            recorded_before: OffsetDateTime,
        ) -> Result<ErasedRows, StorageError> {
            self.pipeline.see_intent("erase stored").await;
            self.pipeline
                .bounds
                .lock()
                .unwrap()
                .push(("erase stored", Some(recorded_before)));
            self.pipeline.note(format!(
                "erase stored {} intent={}",
                platform.as_str(),
                self.pipeline.intent_recorded().await
            ));
            if self.succeeds {
                Ok(ErasedRows::default())
            } else {
                Err(StorageError::Connection {
                    reason: "database is locked".to_owned(),
                })
            }
        }
    }

    struct PipelineMemory(Pipeline, &'static str);

    #[async_trait]
    impl PlatformDataErasure for PipelineMemory {
        async fn erase(&self, _platform: PlatformId, recorded_before: OffsetDateTime) {
            self.0
                .bounds
                .lock()
                .unwrap()
                .push((self.1, Some(recorded_before)));
            self.0.note(self.1.to_owned());
        }
    }

    fn every_erasure_bounded_by(
        bound: OffsetDateTime,
    ) -> Vec<(&'static str, Option<OffsetDateTime>)> {
        vec![
            ("erase stored", Some(bound)),
            ("memory", Some(bound)),
            ("erased event", Some(bound)),
        ]
    }

    const ERASED_IN_ORDER: [&str; 4] = [
        "persist",
        "erase stored youtube intent=true",
        "memory",
        "erased event",
    ];

    fn erased_in_order() -> Vec<String> {
        ERASED_IN_ORDER.map(str::to_owned).to_vec()
    }

    fn erased_without_a_persist_barrier() -> Vec<String> {
        erased_in_order().split_off(1)
    }

    struct RefusingIntentMoves {
        settings: MemorySettings,
        intent_writes: AtomicUsize,
    }

    fn intent_key(platform: PlatformId) -> String {
        forge_storage::settings::core_settings::PLATFORM_SIGN_OUT_PENDING
            .member_key(platform.as_str())
            .unwrap()
    }

    #[async_trait]
    impl SettingsRepo for RefusingIntentMoves {
        async fn get_raw(
            &self,
            gate: forge_storage::RowGate,
            key: &str,
        ) -> Result<Option<String>, StorageError> {
            self.settings.get_raw(gate, key).await
        }
        async fn delete_raw(
            &self,
            gate: forge_storage::RowGate,
            key: &str,
        ) -> Result<bool, StorageError> {
            self.settings.delete_raw(gate, key).await
        }
        async fn load_rows(
            &self,
            gate: forge_storage::RowGate,
        ) -> Result<Vec<forge_storage::SettingRow>, StorageError> {
            self.settings.load_rows(gate).await
        }
        async fn put_row(
            &self,
            gate: forge_storage::RowGate,
            key: &str,
            value: &str,
            classes: forge_storage::RowClasses,
        ) -> Result<(), StorageError> {
            if key == intent_key(SIGNED_OUT)
                && self.intent_writes.fetch_add(1, Ordering::SeqCst) > 0
            {
                return Err(StorageError::Connection {
                    reason: "database is locked".to_owned(),
                });
            }
            self.settings.put_row(gate, key, value, classes).await
        }
    }

    const NEW_GRANT: &str = "{\"access_token\":\"signed in again\"}";

    async fn signed_in_again_after_a_failed_erasure() -> (Pipeline, Option<String>, OffsetDateTime)
    {
        let pipeline = Pipeline::signed_in();
        pipeline.run(true, false).await.unwrap();
        let parked = pipeline.parked_grant();
        let owed_before = pipeline.pending_instant().await.unwrap();
        pipeline.creds.put(credential_key(SIGNED_OUT), NEW_GRANT);
        pipeline.grant_aged(GrantAge::StoredAt(owed_before + time::Duration::seconds(1)));
        pipeline.steps.lock().unwrap().clear();
        pipeline.bounds.lock().unwrap().clear();
        (pipeline, parked, owed_before)
    }

    fn progress_mark_key() -> String {
        forge_storage::settings::core_settings::PLATFORM_SIGN_OUT_CREDENTIALS_FORGOTTEN
            .member_key(SIGNED_OUT.as_str())
            .unwrap()
    }

    struct RefusingProgressMarks(MemorySettings);

    #[async_trait]
    impl SettingsRepo for RefusingProgressMarks {
        async fn get_raw(
            &self,
            gate: forge_storage::RowGate,
            key: &str,
        ) -> Result<Option<String>, StorageError> {
            self.0.get_raw(gate, key).await
        }
        async fn delete_raw(
            &self,
            gate: forge_storage::RowGate,
            key: &str,
        ) -> Result<bool, StorageError> {
            self.0.delete_raw(gate, key).await
        }
        async fn load_rows(
            &self,
            gate: forge_storage::RowGate,
        ) -> Result<Vec<forge_storage::SettingRow>, StorageError> {
            self.0.load_rows(gate).await
        }
        async fn put_row(
            &self,
            gate: forge_storage::RowGate,
            key: &str,
            value: &str,
            classes: forge_storage::RowClasses,
        ) -> Result<(), StorageError> {
            if key == progress_mark_key() {
                return Err(StorageError::Connection {
                    reason: "database is locked".to_owned(),
                });
            }
            self.0.put_row(gate, key, value, classes).await
        }
    }

    struct BoundsOnly(Mutex<Vec<OffsetDateTime>>);

    #[async_trait]
    impl StoredPlatformData for BoundsOnly {
        async fn erase(
            &self,
            _platform: PlatformId,
            recorded_before: OffsetDateTime,
        ) -> Result<ErasedRows, StorageError> {
            self.0.lock().unwrap().push(recorded_before);
            Ok(ErasedRows::default())
        }
    }

    const AFTER_ANY_STORED_GRANT_UNIX_SECS: i64 = 4_102_444_800;

    struct RefusingDeletes;

    #[async_trait]
    impl CredentialsRepo for RefusingDeletes {
        async fn store(
            &self,
            _: &forge_storage::CredentialId,
            _: &str,
        ) -> Result<(), StorageError> {
            Ok(())
        }
        async fn load(
            &self,
            _: &forge_storage::CredentialId,
        ) -> Result<Option<String>, StorageError> {
            Ok(None)
        }
        async fn delete(&self, _: &forge_storage::CredentialId) -> Result<bool, StorageError> {
            Err(StorageError::Connection {
                reason: "credentials store is read-only".to_owned(),
            })
        }
        async fn list_ids(&self) -> Result<Vec<forge_storage::CredentialId>, StorageError> {
            Ok(Vec::new())
        }
        async fn last_refresh(
            &self,
            _: &forge_storage::CredentialId,
        ) -> Result<Option<time::OffsetDateTime>, StorageError> {
            Ok(None)
        }
        async fn mark_refreshed(
            &self,
            _: &forge_storage::CredentialId,
        ) -> Result<(), StorageError> {
            Ok(())
        }
    }

    fn registry_holds(builtins: &BuiltinRegistry, id: &IntegrationId) -> bool {
        builtins.get(id).is_some()
    }

    async fn listening_port() -> (tokio::net::TcpListener, u16) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    mod teardown {
        use super::*;

        #[rstest::rstest]
        #[case::disconnected(Ok(()), SignOutOutcome::Disconnected)]
        #[case::not_connected(Err(ControlFailure::NotConnected), SignOutOutcome::Disconnected)]
        #[case::transport_failure(Err(ControlFailure::Transport), SignOutOutcome::StillConnected)]
        #[case::unauthorized(Err(ControlFailure::Unauthorized), SignOutOutcome::StillConnected)]
        #[tokio::test]
        async fn disconnects_after_forget(
            #[case] disconnect_outcome: ControlOutcome,
            #[case] outcome: SignOutOutcome,
        ) {
            let journal = Journal::default();
            let control = RecordingControl::answering(disconnect_outcome, &journal);

            let result = entry_over(disconnecting_route(&journal, true), &journal)
                .run(Some(Arc::clone(&control) as Arc<dyn BuiltinControl>))
                .await;

            assert_eq!(
                (result.ok(), journal.lock().unwrap().clone()),
                (Some(outcome), vec!["forget", "disconnect", "release"])
            );
        }

        #[tokio::test]
        async fn skips_disconnect_when_forget_fails() {
            let journal = Journal::default();
            let control = RecordingControl::answering(Ok(()), &journal);

            let result = entry_over(disconnecting_route(&journal, false), &journal)
                .run(Some(Arc::clone(&control) as Arc<dyn BuiltinControl>))
                .await;

            assert_eq!(
                (result.ok(), journal.lock().unwrap().clone()),
                (None, vec!["forget"])
            );
        }

        #[tokio::test]
        async fn reports_disconnected_without_live_connection() {
            let journal = Journal::default();

            let result = entry_over(disconnecting_route(&journal, true), &journal)
                .run(None)
                .await;

            assert_eq!(result.ok(), Some(SignOutOutcome::Disconnected));
        }

        #[rstest::rstest]
        #[case::forgotten(true, Some(SignOutOutcome::Disconnected), vec!["forget", "rebuild"])]
        #[case::forget_failed(false, None, vec!["forget"])]
        #[tokio::test]
        async fn rebuild_never_calls_page_control(
            #[case] deleted: bool,
            #[case] outcome: Option<SignOutOutcome>,
            #[case] steps: Vec<&str>,
        ) {
            let journal = Journal::default();
            let control = RecordingControl::answering(Ok(()), &journal);

            let result = entry_over(rebuilding_route(&journal, deleted), &journal)
                .run(Some(Arc::clone(&control) as Arc<dyn BuiltinControl>))
                .await;

            assert_eq!(
                (
                    result.ok(),
                    journal.lock().unwrap().clone(),
                    control.disconnects.load(Ordering::SeqCst)
                ),
                (outcome, steps, 0)
            );
        }
    }

    mod routes {
        use super::*;

        #[test]
        fn entry_is_none_without_route() {
            let journal = Journal::default();
            let mut routes = SignOutRoutes::default();
            routes.register(subject(), rebuilding_route(&journal, true));
            let sign_out = routes.over(Arc::new(RecordingSlots(journal)));

            assert!(sign_out.entry(&IntegrationId::new("donatello")).is_none());
        }
    }

    mod erasure_scope {
        use super::*;

        #[tokio::test]
        async fn youtube_erases_once_after_rebuild() {
            let journal = Journal::default();
            let erasure = RecordingErasure::on(&journal);
            let route = SignOutRoute {
                forget: completing_forget(&journal, true),
                teardown: Teardown::RebuildSlot {
                    grant_stored_at: no_live_grant(),
                    data: DataOnSignOut::of(PlatformId::YouTube),
                },
            };

            let result = sign_out_erasing(
                PlatformId::YouTube.integration_id(),
                route,
                &journal,
                &erasure,
            )
            .await;

            assert_eq!(
                (
                    result.ok(),
                    journal.lock().unwrap().clone(),
                    erasure.erased()
                ),
                (
                    Some(SignOutOutcome::Disconnected),
                    vec!["forgotten", "rebuild", "erase"],
                    vec![PlatformId::YouTube]
                )
            );
        }

        #[rstest::rstest]
        #[case::twitch(PlatformId::Twitch, false)]
        #[case::youtube(PlatformId::YouTube, true)]
        #[case::kick(PlatformId::Kick, false)]
        fn platform_entry_announces_erasure(#[case] platform: PlatformId, #[case] erases: bool) {
            let sign_out = platform_sign_out();

            let entry = sign_out.entry(&platform.integration_id()).unwrap();

            assert_eq!(entry.erases_platform_data(), erases);
        }

        #[rstest::rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        fn keeping_data_never_announces_erasure(#[case] platform: PlatformId) {
            let sign_out = platform_sign_out();

            let entry = sign_out.entry(&platform.integration_id()).unwrap();

            assert!(!entry.keeping_platform_data().erases_platform_data());
        }

        #[rstest::rstest]
        #[case::obs(forge_obs::OBS_INTEGRATION.id)]
        #[case::vtube(forge_vtube::VTUBE_INTEGRATION.id)]
        #[tokio::test]
        async fn non_platform_sign_out_erases_nothing(#[case] id: IntegrationId) {
            let journal = Journal::default();
            let erasure = RecordingErasure::on(&journal);

            let result =
                sign_out_erasing(id, disconnecting_route(&journal, true), &journal, &erasure).await;

            assert_eq!(
                (result.ok(), erasure.erased()),
                (Some(SignOutOutcome::Disconnected), Vec::new())
            );
        }
    }

    mod sign_out {
        use super::*;

        #[rstest::rstest]
        #[case::token(RevocationReach::Token)]
        #[case::whole_grant(RevocationReach::WholeGrant)]
        #[tokio::test]
        async fn runs_steps_in_order(#[case] reach: RevocationReach) {
            let pipeline = Pipeline::signed_in_revoking(Some(reach));

            let result = pipeline.run(true, true).await;

            let mut expected = vec![
                "forget intent=true staged=true parked=false nudged=false".to_owned(),
                "rebuild nudged=true".to_owned(),
            ];
            expected.extend(erased_in_order());
            assert_eq!(
                (result.ok(), pipeline.steps(), pipeline.parked()),
                (Some(SignOutOutcome::Disconnected), expected, true)
            );
        }

        #[tokio::test]
        async fn bounds_erasures_by_intent_moved_past_persist_barrier() {
            let pipeline = Pipeline::signed_in();
            let rewound = pipeline.clone();
            let forget = pipeline.forget(true);
            let mut routes = SignOutRoutes::default();
            routes.register(
                SIGNED_OUT.integration_id(),
                SignOutRoute {
                    forget: Arc::new(move || {
                        let rewound = rewound.clone();
                        let forgetting = forget();
                        Box::pin(async move {
                            rewound.interrupted_at(signed_out_at()).await;
                            forgetting.await
                        })
                    }),
                    teardown: Teardown::RebuildSlot {
                        grant_stored_at: pipeline.grant_stored_at(),
                        data: DataOnSignOut::Erased,
                    },
                },
            );
            let erasure = pipeline.sign_out(true, true).erasure.clone().unwrap();
            let sign_out = routes
                .over(Arc::new(PipelineRebuild(pipeline.clone())))
                .erasing(Arc::into_inner(erasure).unwrap());

            sign_out
                .entry(&SIGNED_OUT.integration_id())
                .unwrap()
                .run(None)
                .await
                .unwrap();

            let seen = pipeline.intents_seen();
            let moved_to = seen[2].1.unwrap();
            assert_eq!(
                (
                    seen[1],
                    seen[2].0,
                    moved_to > signed_out_at(),
                    pipeline.bounds()
                ),
                (
                    ("persist", Some(signed_out_at())),
                    "erase stored",
                    true,
                    every_erasure_bounded_by(moved_to)
                )
            );
        }

        #[tokio::test]
        async fn unmovable_intent_bounds_erasure_by_erasure_instant() {
            let pipeline = Pipeline::signed_in();

            let result = pipeline
                .run_over(
                    Arc::new(RefusingIntentMoves {
                        settings: pipeline.settings.clone(),
                        intent_writes: AtomicUsize::new(0),
                    }),
                    true,
                    true,
                )
                .await;

            let seen = pipeline.intents_seen();
            let recorded = seen[0].1.unwrap();
            let bound = pipeline.bounds()[0].1.unwrap();
            assert_eq!(
                (
                    result.ok(),
                    seen[2],
                    bound >= recorded,
                    pipeline.bounds(),
                    pipeline.intent_recorded().await
                ),
                (
                    Some(SignOutOutcome::Disconnected),
                    ("erase stored", Some(recorded)),
                    true,
                    every_erasure_bounded_by(bound),
                    false
                )
            );
        }

        #[tokio::test]
        async fn completion_clears_intent_leaving_parked_grant() {
            let pipeline = Pipeline::signed_in();

            pipeline.run(true, true).await.unwrap();

            assert_eq!(
                (
                    pipeline.intent_recorded().await,
                    pipeline.signed_in_still(),
                    pipeline.staged(),
                    pipeline.parked()
                ),
                (false, false, false, true)
            );
        }

        #[tokio::test]
        async fn failed_stored_erasure_reports_pending_erasing_in_memory() {
            let pipeline = Pipeline::signed_in();

            let result = pipeline.run(true, false).await;

            assert_eq!(
                (
                    result.ok(),
                    pipeline.intent_recorded().await,
                    pipeline.steps()[4..].to_vec()
                ),
                (
                    Some(SignOutOutcome::DataErasurePending),
                    true,
                    vec!["memory".to_owned(), "erased event".to_owned()]
                )
            );
        }

        #[tokio::test]
        async fn unrecordable_intent_aborts_before_staging() {
            let pipeline = Pipeline::signed_in();
            pipeline.settings.fail_writes(true);

            let result = pipeline.run(true, true).await;

            assert!(
                matches!(result, Err(PlatformError::Storage { .. })),
                "{result:?}"
            );
            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.signed_in_still(),
                    pipeline.staged(),
                    pipeline.parked()
                ),
                (Vec::<String>::new(), true, false, false)
            );
        }

        #[tokio::test]
        async fn failed_forget_clears_intent_keeping_live_grant() {
            let pipeline = Pipeline::signed_in();

            let result = pipeline.run(false, true).await;

            assert!(
                matches!(result, Err(PlatformError::Storage { .. })),
                "{result:?}"
            );
            assert_eq!(
                (
                    pipeline.intent_recorded().await,
                    pipeline.steps().len(),
                    pipeline.signed_in_still(),
                    pipeline.staged(),
                    pipeline.parked()
                ),
                (false, 1, true, false, false)
            );
        }

        #[rstest::rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::kick(PlatformId::Kick)]
        #[tokio::test]
        async fn non_erasing_platform_skips_erasure(#[case] platform: PlatformId) {
            let pipeline = Pipeline::signed_in_on(platform, Some(RevocationReach::Token));

            let result = pipeline.run(true, true).await;

            assert_eq!(
                (
                    result.ok(),
                    pipeline.steps(),
                    pipeline.settings.write_log().len(),
                    pipeline.signed_in_still(),
                    pipeline.parked()
                ),
                (
                    Some(SignOutOutcome::Disconnected),
                    vec![
                        "forget intent=false staged=true parked=false nudged=false".to_owned(),
                        "rebuild nudged=true".to_owned(),
                    ],
                    0,
                    false,
                    true
                )
            );
        }
    }

    mod boot_resume {
        use super::*;

        #[rstest::rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::kick(PlatformId::Kick)]
        #[tokio::test]
        async fn ignores_intent_of_non_erasing_platform(#[case] platform: PlatformId) {
            let pipeline = Pipeline::signed_in_on(platform, Some(RevocationReach::Token));
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.signed_in_still(),
                    pipeline.parked()
                ),
                (Vec::<String>::new(), true, false)
            );
        }

        #[rstest::rstest]
        #[case::before(grant_stored_at_instant())]
        #[case::at(signed_out_at())]
        #[tokio::test]
        async fn forgets_grant_not_newer_than_sign_out(#[case] stored_at: OffsetDateTime) {
            let pipeline = Pipeline::signed_in();
            pipeline.grant_aged(GrantAge::StoredAt(stored_at));
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline.resume(true, true).await;

            let mut expected =
                vec!["forget intent=true staged=true parked=false nudged=false".to_owned()];
            expected.extend(erased_in_order());
            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.intent_recorded().await,
                    pipeline.signed_in_still(),
                    pipeline.revoker.revokes.load(Ordering::SeqCst)
                ),
                (expected, false, false, 0)
            );
        }

        #[tokio::test]
        async fn bounds_erasure_by_moved_instant() {
            let pipeline = Pipeline::signed_in();
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline.resume(true, true).await;

            let moved_to = pipeline.intents_seen()[2].1.unwrap();
            assert_eq!(
                (moved_to > signed_out_at(), pipeline.bounds()),
                (true, every_erasure_bounded_by(moved_to))
            );
        }

        #[tokio::test]
        async fn keeps_grant_newer_than_sign_out() {
            let pipeline = Pipeline::signed_in();
            pipeline.grant_aged(GrantAge::StoredAt(
                signed_out_at() + time::Duration::nanoseconds(1),
            ));
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.bounds(),
                    pipeline.stored_grant(),
                    pipeline.staged(),
                    pipeline.parked(),
                    pipeline.intent_recorded().await
                ),
                (
                    erased_without_a_persist_barrier(),
                    every_erasure_bounded_by(signed_out_at()),
                    Some(GRANT.to_owned()),
                    false,
                    false,
                    false
                )
            );
        }

        #[tokio::test]
        async fn bounds_erasure_by_sign_out_without_grant() {
            let pipeline = Pipeline::signed_in();
            pipeline.creds.delete(&pipeline.live_id()).await.unwrap();
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.bounds(),
                    pipeline.intent_recorded().await
                ),
                (
                    erased_without_a_persist_barrier(),
                    every_erasure_bounded_by(signed_out_at()),
                    false
                )
            );
        }

        #[tokio::test]
        async fn defers_when_credentials_unreadable() {
            let pipeline = Pipeline::signed_in();
            pipeline.grant_aged(GrantAge::Unreadable);
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.signed_in_still(),
                    pipeline.staged(),
                    pipeline.pending_instant().await
                ),
                (Vec::<String>::new(), true, false, Some(signed_out_at()))
            );
        }

        #[tokio::test]
        async fn trusts_progress_mark_over_grant_age() {
            let pipeline = Pipeline::signed_in();
            pipeline.interrupted_at(signed_out_at()).await;
            record_sign_out_credentials_forgotten(&pipeline.settings, SIGNED_OUT)
                .await
                .unwrap();

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.bounds(),
                    pipeline.stored_grant(),
                    pipeline.parked()
                ),
                (
                    erased_without_a_persist_barrier(),
                    every_erasure_bounded_by(signed_out_at()),
                    Some(GRANT.to_owned()),
                    false
                )
            );
        }

        #[rstest::rstest]
        #[case::older_forgotten(grant_stored_at_instant(), true)]
        #[case::newer_kept(signed_out_at() + time::Duration::seconds(1), false)]
        #[tokio::test]
        async fn judges_grant_by_age_when_mark_unreadable(
            #[case] stored_at: OffsetDateTime,
            #[case] forgotten: bool,
        ) {
            let pipeline = Pipeline::signed_in();
            pipeline.grant_aged(GrantAge::StoredAt(stored_at));
            pipeline.interrupted_at(signed_out_at()).await;
            pipeline.settings.fail_reads_for(&progress_mark_key());

            pipeline.resume(true, true).await;

            assert_eq!(
                (!pipeline.signed_in_still(), pipeline.bounds().len()),
                (forgotten, 3)
            );
        }

        #[tokio::test]
        async fn keeps_intent_while_forget_fails() {
            let pipeline = Pipeline::signed_in();
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline.resume(false, true).await;

            assert_eq!(
                (
                    pipeline.intent_recorded().await,
                    pipeline.steps().len(),
                    pipeline.signed_in_still(),
                    pipeline.staged(),
                    pipeline.parked()
                ),
                (true, 1, true, false, false)
            );
        }

        #[tokio::test]
        async fn queues_staged_grant_after_crash_past_forget() {
            let pipeline = Pipeline::signed_in();
            pipeline.interrupted_at(signed_out_at()).await;
            pipeline.creds.put(&staged_key(SIGNED_OUT), GRANT);
            pipeline.creds.delete(&pipeline.live_id()).await.unwrap();

            pipeline.resume(true, true).await;

            assert_eq!(
                (pipeline.creds.ids(), pipeline.intent_recorded().await),
                (
                    vec![
                        ParkedCredentials::parked_id(&pipeline.live_id())
                            .as_str()
                            .to_owned()
                    ],
                    false
                )
            );
        }

        #[tokio::test]
        async fn is_noop_without_pending_sign_out() {
            let pipeline = Pipeline::signed_in();

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.signed_in_still(),
                    pipeline.parked()
                ),
                (Vec::<String>::new(), true, false)
            );
        }

        #[tokio::test]
        async fn after_reauthorize_retries_only_owed_erasure() {
            let (pipeline, parked, _) = signed_in_again_after_a_failed_erasure().await;

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.steps(),
                    pipeline.stored_grant(),
                    pipeline.staged(),
                    pipeline.parked_grant(),
                    pipeline.intent_recorded().await
                ),
                (
                    erased_without_a_persist_barrier(),
                    Some(NEW_GRANT.to_owned()),
                    false,
                    parked,
                    false
                )
            );
        }

        #[tokio::test]
        async fn after_reauthorize_bounds_erasure_by_old_session() {
            let (pipeline, _, owed_before) = signed_in_again_after_a_failed_erasure().await;

            pipeline.resume(true, true).await;

            assert_eq!(pipeline.bounds(), every_erasure_bounded_by(owed_before));
        }

        #[tokio::test]
        async fn after_reauthorize_keeps_owed_erasure_while_failing() {
            let (pipeline, _, _) = signed_in_again_after_a_failed_erasure().await;

            pipeline.resume(true, false).await;

            assert_eq!(
                (
                    pipeline.intent_recorded().await,
                    pipeline.credentials_marked_forgotten().await,
                    pipeline.stored_grant()
                ),
                (true, true, Some(NEW_GRANT.to_owned()))
            );
        }

        #[tokio::test]
        async fn marks_credentials_forgotten_after_interrupted_forget() {
            let pipeline = Pipeline::signed_in();
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline.resume(true, false).await;

            assert_eq!(
                (
                    pipeline.credentials_marked_forgotten().await,
                    pipeline.intent_recorded().await,
                    pipeline.signed_in_still(),
                    pipeline.parked()
                ),
                (true, true, false, true)
            );
        }

        #[tokio::test]
        async fn is_noop_after_reauthorize() {
            let pipeline = Pipeline::signed_in();
            pipeline.reauthorize(true).await.unwrap();
            pipeline.steps.lock().unwrap().clear();

            pipeline.resume(true, true).await;

            assert_eq!(pipeline.steps(), Vec::<String>::new());
        }

        #[rstest::rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::kick(PlatformId::Kick)]
        #[tokio::test]
        async fn queues_grant_left_staged_by_interrupted_reauthorize(#[case] platform: PlatformId) {
            let pipeline = Pipeline::signed_in_on(platform, Some(RevocationReach::Token));
            pipeline.creds.put(&staged_key(platform), GRANT);
            pipeline.creds.delete(&pipeline.live_id()).await.unwrap();

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.creds.ids(),
                    pipeline.parked_grant(),
                    pipeline.steps()
                ),
                (
                    vec![
                        ParkedCredentials::parked_id(&pipeline.live_id())
                            .as_str()
                            .to_owned()
                    ],
                    Some(GRANT.to_owned()),
                    Vec::<String>::new()
                )
            );
        }

        #[tokio::test]
        async fn queues_staged_grant_replaced_by_sign_in() {
            let pipeline = Pipeline::signed_in();
            pipeline.interrupted_at(signed_out_at()).await;
            pipeline.creds.put(&staged_key(SIGNED_OUT), GRANT);
            pipeline.creds.put(credential_key(SIGNED_OUT), NEW_GRANT);
            pipeline.grant_aged(GrantAge::StoredAt(
                signed_out_at() + time::Duration::seconds(1),
            ));

            pipeline.resume(true, true).await;

            assert_eq!(
                (
                    pipeline.bounds(),
                    pipeline.stored_grant(),
                    pipeline.parked_grant(),
                    pipeline.staged()
                ),
                (
                    every_erasure_bounded_by(signed_out_at()),
                    Some(NEW_GRANT.to_owned()),
                    Some(GRANT.to_owned()),
                    false
                )
            );
        }

        #[rstest::rstest]
        #[case::sign_out_before_grant_kept(OffsetDateTime::UNIX_EPOCH, true)]
        #[case::sign_out_after_grant_forgotten(
            OffsetDateTime::from_unix_timestamp(AFTER_ANY_STORED_GRANT_UNIX_SECS).unwrap(),
            false
        )]
        #[tokio::test]
        async fn platform_route_judges_youtube_grant_by_age(
            #[case] signed_out_at: OffsetDateTime,
            #[case] kept: bool,
        ) {
            let creds = Arc::new(MemoryCredentials::holding(
                credential_key(PlatformId::YouTube),
                GRANT,
            ));
            let settings = MemorySettings::new();
            record_sign_out_intent(&settings, PlatformId::YouTube, signed_out_at)
                .await
                .unwrap();
            let mut routes = SignOutRoutes::default();
            routes.register(
                PlatformId::YouTube.integration_id(),
                SignOutRoute::platform(
                    PlatformId::YouTube,
                    PlatformCredentialManagers::default(),
                    Arc::clone(&creds) as Arc<dyn CredentialsRepo>,
                ),
            );
            let stored = Arc::new(BoundsOnly(Mutex::new(Vec::new())));
            let sign_out = routes
                .over(Arc::new(JournalSlots(Journal::default())))
                .erasing(SignOutErasure {
                    intents: Arc::new(settings),
                    revocations: PendingRevocations::new(
                        Arc::clone(&creds) as Arc<dyn CredentialsRepo>,
                        HashMap::new(),
                    ),
                    published: Arc::new(NothingBuffered),
                    stored: Arc::clone(&stored) as Arc<dyn StoredPlatformData>,
                    in_memory: Vec::new(),
                });

            sign_out.resume_pending().await;

            assert_eq!(
                (
                    creds.stored(credential_key(PlatformId::YouTube)).is_some(),
                    stored.0.lock().unwrap().len()
                ),
                (kept, 1)
            );
        }
    }

    mod reauthorize {
        use super::*;

        #[tokio::test]
        async fn rebuilds_without_erasing() {
            let pipeline = Pipeline::signed_in();

            let result = pipeline.reauthorize(true).await;

            assert_eq!(
                (result.ok(), pipeline.steps()),
                (
                    Some(SignOutOutcome::Disconnected),
                    vec![
                        "forget intent=false staged=true parked=false nudged=false".to_owned(),
                        "rebuild nudged=true".to_owned(),
                    ]
                )
            );
        }

        #[tokio::test]
        async fn queues_replaced_grant_for_revocation() {
            let pipeline = Pipeline::signed_in();

            pipeline.reauthorize(true).await.unwrap();

            assert_eq!(
                (
                    pipeline.intent_recorded().await,
                    pipeline.signed_in_still(),
                    pipeline.staged(),
                    pipeline.parked()
                ),
                (false, false, false, true)
            );
        }

        #[rstest::rstest]
        #[case::token(RevocationReach::Token)]
        #[case::whole_grant(RevocationReach::WholeGrant)]
        #[tokio::test]
        async fn failed_forget_refuses_reauthorize(#[case] reach: RevocationReach) {
            let pipeline = Pipeline::signed_in_revoking(Some(reach));

            let result = pipeline.reauthorize(false).await;

            assert!(
                matches!(result, Err(PlatformError::Storage { .. })),
                "{result:?}"
            );
        }

        #[rstest::rstest]
        #[case::token(RevocationReach::Token)]
        #[case::whole_grant(RevocationReach::WholeGrant)]
        #[tokio::test]
        async fn failed_forget_changes_nothing(#[case] reach: RevocationReach) {
            let pipeline = Pipeline::signed_in_revoking(Some(reach));

            let _refused = pipeline.reauthorize(false).await;

            assert_eq!(
                (
                    pipeline.steps().len(),
                    pipeline.signed_in_still(),
                    pipeline.staged(),
                    pipeline.parked()
                ),
                (1, true, false, false)
            );
        }

        #[tokio::test]
        async fn whole_grant_platform_parks_nothing() {
            let pipeline = Pipeline::signed_in_revoking(Some(RevocationReach::WholeGrant));

            let result = pipeline.reauthorize(true).await;

            assert_eq!(
                (
                    result.ok(),
                    pipeline.steps(),
                    pipeline.signed_in_still(),
                    pipeline.parked()
                ),
                (
                    Some(SignOutOutcome::Disconnected),
                    vec![
                        "forget intent=false staged=false parked=false nudged=false".to_owned(),
                        "rebuild nudged=false".to_owned(),
                    ],
                    false,
                    false
                )
            );
        }

        #[tokio::test]
        async fn platform_without_revoker_parks_nothing() {
            let pipeline = Pipeline::signed_in_revoking(None);

            let result = pipeline.reauthorize(true).await;

            assert_eq!(
                (
                    result.ok(),
                    pipeline.steps().len(),
                    pipeline.intent_recorded().await,
                    pipeline.signed_in_still(),
                    pipeline.staged(),
                    pipeline.parked()
                ),
                (
                    Some(SignOutOutcome::Disconnected),
                    2,
                    false,
                    false,
                    false,
                    false
                )
            );
        }

        #[tokio::test]
        async fn writes_no_sign_out_progress() {
            let pipeline = Pipeline::signed_in();

            let result = pipeline
                .sign_out(true, false)
                .entry(&SIGNED_OUT.integration_id())
                .unwrap()
                .keeping_platform_data()
                .run(None)
                .await;

            assert_eq!(
                (result.ok(), pipeline.settings.write_log().len()),
                (Some(SignOutOutcome::Disconnected), 0)
            );
        }
    }

    mod progress_mark {
        use super::*;

        #[tokio::test]
        async fn unrecordable_mark_still_completes_live_sign_out() {
            let pipeline = Pipeline::signed_in();

            let result = pipeline
                .run_over(
                    Arc::new(RefusingProgressMarks(pipeline.settings.clone())),
                    true,
                    true,
                )
                .await;

            assert_eq!(
                (
                    result.ok(),
                    pipeline.signed_in_still(),
                    pipeline.intent_recorded().await
                ),
                (Some(SignOutOutcome::Disconnected), false, false)
            );
        }

        #[tokio::test]
        async fn unrecordable_mark_still_completes_resumed_sign_out() {
            let pipeline = Pipeline::signed_in();
            pipeline.interrupted_at(signed_out_at()).await;

            pipeline
                .sign_out_over(
                    Arc::new(RefusingProgressMarks(pipeline.settings.clone())),
                    true,
                    true,
                )
                .resume_pending()
                .await;

            assert_eq!(
                (
                    pipeline.signed_in_still(),
                    pipeline.bounds().len(),
                    pipeline.intent_recorded().await
                ),
                (false, 3, false)
            );
        }
    }

    mod failed_delete {
        use super::*;

        #[tokio::test]
        async fn keeps_obs_client_installed() {
            let (_listener, port) = listening_port().await;
            let builtins = BuiltinRegistry::default();
            let seed = ObsInstallSeed::new(builtins.clone());
            let client = forge_obs::ObsClient::connect(
                forge_obs::ObsConnectConfig {
                    endpoint: forge_obs::ObsEndpoint::parse(&format!("127.0.0.1:{port}"), "")
                        .unwrap(),
                    timing: forge_obs::ObsTiming::default(),
                },
                Arc::new(forge_events::test_support::NullPublisher),
            )
            .await
            .unwrap();
            client.set_auto_reconnect(false);
            seed.install(Arc::new(client));
            let journal = Journal::default();
            let control = RecordingControl::answering(Ok(()), &journal);

            let result = entry_over(
                SignOutRoute::obs(Arc::new(RefusingDeletes), seed.clone()),
                &journal,
            )
            .run(Some(Arc::clone(&control) as Arc<dyn BuiltinControl>))
            .await;

            assert!(
                matches!(result, Err(PlatformError::Storage { .. })),
                "{result:?}"
            );
            assert_eq!(
                (
                    registry_holds(&builtins, &forge_obs::OBS_INTEGRATION.id),
                    seed.live().is_some(),
                    control.disconnects.load(Ordering::SeqCst)
                ),
                (true, true, 0)
            );
        }

        #[tokio::test]
        async fn keeps_platform_slot_running() {
            let journal = Journal::default();
            let route = SignOutRoute::platform(
                PlatformId::Kick,
                PlatformCredentialManagers::default(),
                Arc::new(RefusingDeletes),
            );

            let result = entry_over(route, &journal).run(None).await;

            assert!(
                matches!(result, Err(PlatformError::Storage { .. })),
                "{result:?}"
            );
            assert_eq!(journal.lock().unwrap().clone(), Vec::<&str>::new());
        }
    }
}
