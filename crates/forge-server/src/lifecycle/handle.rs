use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use forge_overlay_delivery::{OverlaySampleSource, OverlayServiceHandle};
use forge_storage::OverlayId;

use crate::access::overlay_token::OverlayTokenState;
use forge_types::{ClipCapability, Secret};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, watch};

use crate::access::auth::AuthState;
use crate::access::origin::build_allowed_origins;
use crate::config::ServerSettings;
use crate::delivery::bus_adapter::ClientId;
use crate::files::audio_clips::{AudioClipStore, ClipOffer, ClipOutcomeHandle, ClipTicket};
use crate::lifecycle::run_state::{Generation, RunState, ServerRunWatch};
use crate::lifecycle::server::AppState;
use crate::{ServerError, lifecycle::server};

pub(crate) const CONNECTION_DRAIN_BUDGET: Duration = Duration::from_secs(5);

struct HandleInner {
    join: Option<tokio::task::JoinHandle<Result<(), ServerError>>>,
    shutdown_tx: Option<watch::Sender<bool>>,
    state: AppState,
    bind_addr: SocketAddr,
}

#[derive(Clone)]
pub struct ServerHandle {
    inner: Arc<Mutex<HandleInner>>,
    lifecycle: Arc<Mutex<()>>,
    run_state: RunState,
    pub(crate) auth: Arc<AuthState>,
    audio_clips: Arc<AudioClipStore>,
}

impl ServerHandle {
    pub(crate) fn new(
        join: tokio::task::JoinHandle<Result<(), ServerError>>,
        shutdown_tx: watch::Sender<bool>,
        state: AppState,
        bind_addr: SocketAddr,
        run_state_tx: watch::Sender<bool>,
    ) -> Self {
        Self {
            lifecycle: Arc::new(Mutex::new(())),
            auth: Arc::clone(&state.auth),
            audio_clips: Arc::clone(&state.audio_clips),
            inner: Arc::new(Mutex::new(HandleInner {
                join: Some(join),
                shutdown_tx: Some(shutdown_tx),
                state,
                bind_addr,
            })),
            run_state: RunState::new(run_state_tx),
        }
    }

    pub(crate) fn stopped(state: AppState, bind_addr: SocketAddr) -> Self {
        let (run_state_tx, _run_state_rx) = watch::channel(false);
        Self {
            lifecycle: Arc::new(Mutex::new(())),
            auth: Arc::clone(&state.auth),
            audio_clips: Arc::clone(&state.audio_clips),
            inner: Arc::new(Mutex::new(HandleInner {
                join: None,
                shutdown_tx: None,
                state,
                bind_addr,
            })),
            run_state: RunState::new(run_state_tx),
        }
    }

    pub(crate) fn adopt_generation(&self, mut reported: watch::Receiver<bool>) -> Generation {
        let generation = self.run_state.claim();
        let run_state = self.run_state.clone();
        tokio::spawn(async move {
            while reported.changed().await.is_ok() {
                if !*reported.borrow_and_update() {
                    break;
                }
            }
            run_state.report_stopped(generation);
        });
        generation
    }

    pub fn run_state(&self) -> ServerRunWatch {
        self.run_state.subscribe()
    }

    pub async fn stop(&self) -> Result<(), ServerError> {
        let _lifecycle = self.lifecycle.lock().await;
        self.stop_serving().await
    }

    async fn stop_serving(&self) -> Result<(), ServerError> {
        let (shutdown_tx, join, bus_adapter, drain_budget) = {
            let mut guard = self.inner.lock().await;

            if guard.shutdown_tx.is_none() {
                return Ok(());
            }

            guard.state.audio_clips.discard_all();

            (
                guard.shutdown_tx.take(),
                guard.join.take(),
                Arc::clone(&guard.state.bus_adapter),
                guard.state.timing.connection_drain_budget,
            )
        };

        if let Some(tx) = shutdown_tx {
            tx.send_replace(true);
        }

        self.run_state.stop();

        bus_adapter.broadcast_close().await;

        let drain = async {
            let Some(join) = join else {
                return;
            };
            match join.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::warn!(%error, "server stopped with an error"),
                Err(error) => tracing::warn!(%error, "server task ended abnormally"),
            }
        };

        if tokio::time::timeout(drain_budget, drain).await.is_err() {
            tracing::warn!(budget = ?drain_budget, "server connections did not drain in time");
        }

        Ok(())
    }

    pub async fn restart(&self) -> Result<(), ServerError> {
        let _lifecycle = self.lifecycle.lock().await;
        let state = {
            let guard = self.inner.lock().await;
            guard.state.clone()
        };

        let settings = ServerSettings::load(state.settings.as_ref())
            .await
            .map_err(ServerError::Storage)?;

        if !settings.enabled {
            self.stop_serving().await?;
            return Err(ServerError::Disabled);
        }

        let bind_addr = settings.bind_socket()?;
        let overlay_root = settings
            .overlay_root_override()
            .unwrap_or_else(|| state.default_overlay_root.as_ref().clone());

        server::validate_lan_bind(&bind_addr, settings.lan_bind_enabled)?;

        self.stop_serving().await?;
        state
            .auth
            .set_reads_required(settings.auth_required_for_reads);
        state
            .auth
            .set_lan_exposed(server::is_lan_bind(bind_addr.ip()));
        state
            .auth
            .overlay_token()
            .set_required(settings.http_overlay_require_token);

        let listener = TcpListener::bind(bind_addr)
            .await
            .map_err(|source| ServerError::Bind {
                addr: bind_addr.to_string(),
                source,
            })?;
        let bind_addr = listener.local_addr().unwrap_or(bind_addr);
        let allowed_origins = Arc::new(build_allowed_origins(
            bind_addr,
            &settings.additional_origins,
        ));

        let new_state = AppState {
            auth: Arc::clone(&state.auth),
            bus: Arc::clone(&state.bus),
            bus_adapter: Arc::clone(&state.bus_adapter),
            actions: Arc::clone(&state.actions),
            globals: Arc::clone(&state.globals),
            user_globals: Arc::clone(&state.user_globals),
            overlays: Arc::clone(&state.overlays),
            credentials: Arc::clone(&state.credentials),
            settings: Arc::clone(&state.settings),
            server_info: Arc::clone(&state.server_info),
            action_engine: Arc::clone(&state.action_engine),
            audio_clips: Arc::clone(&state.audio_clips),
            overlay_root: Arc::new(overlay_root),
            default_overlay_root: Arc::clone(&state.default_overlay_root),
            overlay_cors_any_origin: settings.overlay_cors_any_origin,
            bind_addr,
            allowed_origins,
            timing: state.timing,
        };

        let (reported_tx, reported_rx) = watch::channel(true);
        let (join, shutdown_tx) =
            server::serve_on_with_shutdown(listener, new_state.clone(), reported_tx);
        let generation = self.adopt_generation(reported_rx);

        let mut guard = self.inner.lock().await;
        guard.join = Some(join);
        guard.shutdown_tx = Some(shutdown_tx);
        guard.state = new_state;
        guard.bind_addr = bind_addr;
        drop(guard);

        self.run_state.report_running(generation);

        Ok(())
    }

    pub async fn bearer_token(&self) -> Secret {
        self.auth.current_token().await
    }

    pub async fn regenerate_bearer_token(&self) -> Result<Secret, ServerError> {
        let state = self.inner.lock().await.state.clone();
        state.auth.regenerate(state.credentials.as_ref()).await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reads_require_auth(&self) -> bool {
        self.auth.reads_required()
    }

    pub async fn set_reads_require_auth(&self, required: bool) -> Result<(), ServerError> {
        let state = self.inner.lock().await.state.clone();
        ServerSettings::save_auth_required_for_reads(state.settings.as_ref(), required).await?;
        state.auth.set_reads_required(required);
        Ok(())
    }

    pub fn overlay_token(&self) -> Secret {
        self.auth.overlay_token().current()
    }

    pub fn set_http_overlay_token_required(&self, required: bool) {
        self.auth.overlay_token().set_required(required);
    }

    pub async fn regenerate_overlay_token(
        &self,
        overlay_service: &OverlayServiceHandle,
        samples: &dyn OverlaySampleSource,
    ) -> Result<Secret, ServerError> {
        let state = self.inner.lock().await.state.clone();
        let gate = state.auth.overlay_token();
        let fresh = OverlayTokenState::stage_rotation(state.credentials.as_ref()).await?;
        let reissued = match state.overlays.reissue_all_credentials().await {
            Ok(reissued) => reissued,
            Err(reissue_error) => {
                return match gate.abandon_rotation(state.credentials.as_ref()).await {
                    Ok(()) => Err(reissue_error.into()),
                    Err(restore_error) => {
                        tracing::error!(error = %restore_error, "could not restore the previous overlay token after an aborted rotation");
                        gate.commit_rotation(fresh.clone());
                        Err(ServerError::OverlayTokenRestoreFailed {
                            token: fresh,
                            reason: format!("{reissue_error}; {restore_error}"),
                        })
                    }
                };
            }
        };
        gate.commit_rotation(fresh.clone());
        for identity in &reissued {
            state.bus_adapter.revoke_overlay(identity).await;
        }
        let incomplete = |reason: String| ServerError::OverlayRotationIncomplete {
            token: fresh.clone(),
            reason,
        };
        let pass = overlay_service
            .materialize_all(samples)
            .await
            .map_err(|e| incomplete(e.to_string()))?;
        if pass.failed > 0 {
            return Err(incomplete(format!(
                "{} overlay pages failed to rewrite",
                pass.failed
            )));
        }
        Ok(fresh)
    }

    pub async fn bind_addr(&self) -> SocketAddr {
        self.inner.lock().await.bind_addr
    }

    pub async fn overlay_root(&self) -> Arc<std::path::PathBuf> {
        Arc::clone(&self.inner.lock().await.state.overlay_root)
    }

    pub fn offer_audio_clip(
        &self,
        owner: &OverlayId,
        offer: ClipOffer,
    ) -> Result<(ClipTicket, ClipOutcomeHandle), ServerError> {
        self.audio_clips.offer(owner, offer)
    }

    pub fn revoke_audio_clip(&self, capability: &ClipCapability) -> bool {
        self.audio_clips.revoke(capability.expose())
    }

    pub fn admit_audio_players(&self, capability: &ClipCapability, players: usize) -> bool {
        self.audio_clips.admit_players(capability.expose(), players)
    }

    pub fn hold_audio_clip(&self, capability: &ClipCapability) -> bool {
        self.audio_clips.hold(capability.expose())
    }

    pub fn release_audio_clip(&self, capability: &ClipCapability) -> bool {
        self.audio_clips.release_hold(capability.expose())
    }

    pub async fn snapshot(&self) -> crate::delivery::snapshot::ServerSnapshot {
        let state = self.inner.lock().await.state.clone();
        crate::delivery::snapshot::build_server_snapshot(&state.server_info, &state.bus_adapter)
            .await
    }

    pub async fn kick_client(&self, id: ClientId) -> bool {
        let state = self.inner.lock().await.state.clone();
        state.bus_adapter.kick_client(id).await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_overlay_delivery::OverlayServiceParts;
    use forge_storage::{CredentialsRepo, SettingsRepo};
    use rstest::rstest;

    use super::*;
    use crate::delivery::bus_adapter::{BusAdapter, ClientFilterSet, OverlayClientClass};
    use crate::delivery::delivery_hub::DeliveryHub;
    use crate::lifecycle::server::stopped_server;
    use crate::test_support::fixtures::{
        MemoryCredentials, TestDataProvider, mem_settings, server_config, test_dp,
    };
    use forge_storage::test_support::INJECTED_FAILURE_REASON;

    async fn stopped_handle() -> ServerHandle {
        stopped_handle_over(
            mem_settings() as Arc<dyn SettingsRepo>,
            Arc::new(MemoryCredentials::default()),
        )
        .await
    }

    async fn stopped_handle_over(
        settings: Arc<dyn SettingsRepo>,
        credentials: Arc<MemoryCredentials>,
    ) -> ServerHandle {
        stopped_server(server_config(settings, credentials, test_dp()))
            .await
            .expect("a stopped handle")
    }

    const PREVIOUS_OVERLAY_TOKEN: &str = "fgo_previous-live-token";

    fn credentials_refusing_to_restore(previous: &str) -> Arc<MemoryCredentials> {
        let credentials = Arc::new(MemoryCredentials::holding(
            forge_storage::SERVER_OVERLAY_TOKEN_CREDENTIAL_ID,
            previous,
        ));
        credentials.refuse_writes_of(previous);
        credentials
    }

    async fn rotation_handle(
        reissue: Result<Vec<OverlayId>, forge_storage::StorageError>,
    ) -> (ServerHandle, Arc<MemoryCredentials>) {
        rotation_handle_over(reissue, Arc::new(MemoryCredentials::default())).await
    }

    async fn rotation_handle_over(
        reissue: Result<Vec<OverlayId>, forge_storage::StorageError>,
        credentials: Arc<MemoryCredentials>,
    ) -> (ServerHandle, Arc<MemoryCredentials>) {
        let mut dp = TestDataProvider::new();
        let reissue = std::sync::Mutex::new(Some(reissue));
        dp.overlay()
            .expect_reissue_all_credentials()
            .returning(move || reissue.lock().expect("lock").take().expect("one reissue"));
        let config = server_config(
            mem_settings() as Arc<dyn SettingsRepo>,
            Arc::clone(&credentials) as Arc<dyn CredentialsRepo>,
            Arc::new(dp),
        );
        (
            stopped_server(config).await.expect("a stopped handle"),
            credentials,
        )
    }

    struct NeutralSamples;

    #[async_trait::async_trait]
    impl OverlaySampleSource for NeutralSamples {
        async fn sample(&self, _: &OverlayId) -> forge_overlay::SampleContext {
            forge_overlay::SampleContext::neutral()
        }
    }

    async fn empty_overlay_service(root: &std::path::Path) -> OverlayServiceHandle {
        let mut repo = forge_storage::MockOverlayRepo::new();
        repo.expect_list().returning(|| Ok(Vec::new()));
        let settings = mem_settings();
        settings
            .seed(
                &forge_storage::settings::core_settings::SERVER_OVERLAY_ROOT,
                &Some(root.to_string_lossy().into_owned()),
            )
            .expect("overlay root setting");
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        OverlayServiceHandle::new(OverlayServiceParts {
            default_root: std::path::PathBuf::new(),
            date_names: forge_bus::DateNamesHandle::default(),
            tasks: forge_net::TaskOwner::new(),
            repo: Arc::new(repo),
            settings: settings as Arc<dyn SettingsRepo>,
            kinds: Arc::new(forge_overlay::OverlayKindRegistry::new()),
            bus: Arc::clone(&bus),
            frames: Arc::new(DeliveryHub::new(bus)),
            media: None,
            speaker: None,
            latest: None,
        })
    }

    async fn live_overlay_page(
        handle: &ServerHandle,
        identity: &OverlayId,
    ) -> tokio::sync::broadcast::Receiver<crate::delivery::bus_adapter::WsFrame> {
        let adapter = adapter_of(handle).await;
        let (client, _initial_rx) = adapter
            .register_client(ClientFilterSet::new(HashSet::new()))
            .await;
        adapter
            .promote_to_overlay(
                client.id,
                identity.clone(),
                OverlayClientClass::BrowserSource,
            )
            .await
            .expect("a just-registered client is still on the registry")
    }

    fn received_close(
        page: &mut tokio::sync::broadcast::Receiver<crate::delivery::bus_adapter::WsFrame>,
    ) -> bool {
        std::iter::from_fn(|| page.try_recv().ok())
            .any(|frame| matches!(frame, crate::delivery::bus_adapter::WsFrame::Close))
    }

    fn stored_overlay_token(credentials: &MemoryCredentials) -> Option<String> {
        credentials.stored(forge_storage::SERVER_OVERLAY_TOKEN_CREDENTIAL_ID)
    }

    async fn adapter_of(handle: &ServerHandle) -> Arc<BusAdapter> {
        Arc::clone(&handle.inner.lock().await.state.bus_adapter)
    }

    mod overlay_rotation {
        use super::*;

        async fn rotated(
            reissue: Result<Vec<OverlayId>, forge_storage::StorageError>,
        ) -> (ServerHandle, Arc<MemoryCredentials>, Secret, Secret) {
            let root = tempfile::tempdir().expect("tempdir");
            let (handle, slots) = rotation_handle(reissue).await;
            let old = handle.auth.overlay_token().current();
            let fresh = handle
                .regenerate_overlay_token(
                    &empty_overlay_service(root.path()).await,
                    &NeutralSamples,
                )
                .await
                .expect("regenerate");
            (handle, slots, old, fresh)
        }

        #[tokio::test]
        async fn refuses_old_token() {
            let (handle, _slots, old, _fresh) = rotated(Ok(Vec::new())).await;

            assert!(!handle.auth.overlay_token().verify(old.expose()));
        }

        #[tokio::test]
        async fn persists_new_token() {
            let (_handle, slots, _old, fresh) = rotated(Ok(Vec::new())).await;

            assert_eq!(
                stored_overlay_token(&slots).as_deref(),
                Some(fresh.expose())
            );
        }

        #[tokio::test]
        async fn hands_out_token_gate_admits() {
            let (handle, _slots, _old, _fresh) = rotated(Ok(Vec::new())).await;

            assert!(
                handle
                    .auth
                    .overlay_token()
                    .verify(handle.overlay_token().expose())
            );
        }

        #[tokio::test]
        async fn closes_live_page_of_reissued_overlay() {
            let root = tempfile::tempdir().expect("tempdir");
            let alerts = OverlayId::new("alerts");
            let (handle, _slots) = rotation_handle(Ok(vec![alerts.clone()])).await;
            let mut page = live_overlay_page(&handle, &alerts).await;

            handle
                .regenerate_overlay_token(
                    &empty_overlay_service(root.path()).await,
                    &NeutralSamples,
                )
                .await
                .expect("regenerate");

            assert!(received_close(&mut page));
        }

        #[tokio::test]
        async fn failed_reissue_leaves_old_token_in_force() {
            let root = tempfile::tempdir().expect("tempdir");
            let alerts = OverlayId::new("alerts");
            let (handle, slots) = rotation_handle(Err(forge_storage::StorageError::Connection {
                reason: "database is locked".into(),
            }))
            .await;
            let old = handle.auth.overlay_token().current();
            let mut page = live_overlay_page(&handle, &alerts).await;

            let result = handle
                .regenerate_overlay_token(
                    &empty_overlay_service(root.path()).await,
                    &NeutralSamples,
                )
                .await;

            assert!(
                matches!(&result, Err(ServerError::Storage(reason)) if reason.to_string().contains("database is locked")),
                "a restored rotation must report the reissue failure itself: {result:?}"
            );
            assert!(handle.auth.overlay_token().verify(old.expose()));
            assert_eq!(stored_overlay_token(&slots).as_deref(), Some(old.expose()));
            assert!(!received_close(&mut page));
        }

        async fn regenerate_into_unwritable_root()
        -> (ServerHandle, Arc<MemoryCredentials>, Secret, ServerError) {
            let root = tempfile::tempdir().expect("tempdir");
            let not_a_directory = root.path().join("overlays-file");
            tokio::fs::write(&not_a_directory, b"x")
                .await
                .expect("write file");
            let (handle, slots) = rotation_handle(Ok(Vec::new())).await;
            let old = handle.auth.overlay_token().current();
            let error = handle
                .regenerate_overlay_token(
                    &empty_overlay_service(&not_a_directory).await,
                    &NeutralSamples,
                )
                .await
                .expect_err("a failed rewrite must fail the regenerate");
            (handle, slots, old, error)
        }

        #[tokio::test]
        async fn failed_rewrite_reports_live_token() {
            let (handle, slots, old, error) = regenerate_into_unwritable_root().await;

            let ServerError::OverlayRotationIncomplete { token, .. } = &error else {
                panic!("expected an incomplete rotation, got {error:?}");
            };
            let gate = handle.auth.overlay_token();
            assert!(gate.verify(token.expose()));
            assert!(!gate.verify(old.expose()));
            assert_eq!(
                stored_overlay_token(&slots).as_deref(),
                Some(token.expose())
            );
        }

        #[tokio::test]
        async fn failed_rewrite_message_omits_token() {
            let (_handle, _slots, _old, error) = regenerate_into_unwritable_root().await;

            let ServerError::OverlayRotationIncomplete { token, .. } = &error else {
                panic!("expected an incomplete rotation, got {error:?}");
            };
            assert!(!error.to_string().contains(token.expose()));
        }

        async fn regenerate_with_failed_reissue_and_restore() -> (
            ServerHandle,
            Arc<MemoryCredentials>,
            Result<Secret, ServerError>,
        ) {
            let root = tempfile::tempdir().expect("tempdir");
            let (handle, slots) = rotation_handle_over(
                Err(forge_storage::StorageError::Connection {
                    reason: "database is locked".into(),
                }),
                credentials_refusing_to_restore(PREVIOUS_OVERLAY_TOKEN),
            )
            .await;
            let result = handle
                .regenerate_overlay_token(
                    &empty_overlay_service(root.path()).await,
                    &NeutralSamples,
                )
                .await;
            (handle, slots, result)
        }

        #[tokio::test]
        async fn failed_restore_adopts_stored_token_live() {
            let (handle, slots, result) = regenerate_with_failed_reissue_and_restore().await;

            let error = result.expect_err("a failed reissue must fail the regenerate");
            let ServerError::OverlayTokenRestoreFailed { token, .. } = &error else {
                panic!("expected a failed restore, got {error:?}");
            };
            assert!(handle.auth.overlay_token().verify(token.expose()));
            assert_eq!(
                stored_overlay_token(&slots).as_deref(),
                Some(token.expose())
            );
        }

        #[tokio::test]
        async fn failed_restore_refuses_previous_token() {
            let (handle, _slots, result) = regenerate_with_failed_reissue_and_restore().await;

            assert!(result.is_err());
            assert!(!handle.auth.overlay_token().verify(PREVIOUS_OVERLAY_TOKEN));
        }

        #[tokio::test]
        async fn failed_restore_message_omits_new_token() {
            let (_handle, _slots, result) = regenerate_with_failed_reissue_and_restore().await;

            let error = result.expect_err("a failed reissue must fail the regenerate");
            let ServerError::OverlayTokenRestoreFailed { token, reason } = &error else {
                panic!("expected a failed restore, got {error:?}");
            };
            assert!(
                !error.to_string().contains(token.expose()) && !reason.contains(token.expose())
            );
        }
    }

    mod bearer {
        use super::*;

        #[tokio::test]
        async fn regenerate_hands_out_new_token() {
            let handle = stopped_handle().await;

            let fresh = handle.regenerate_bearer_token().await.expect("regenerate");

            assert_eq!(handle.bearer_token().await, fresh);
        }

        #[tokio::test]
        async fn refused_store_keeps_old_token() {
            let slots = Arc::new(MemoryCredentials::default());
            let handle =
                stopped_handle_over(mem_settings() as Arc<dyn SettingsRepo>, Arc::clone(&slots))
                    .await;
            let old = handle.bearer_token().await;
            slots.refuse_every_write(true);

            let result = handle.regenerate_bearer_token().await;

            assert!(
                matches!(&result, Err(ServerError::Storage(reason)) if reason.to_string().contains(forge_storage::test_support::REFUSED_WRITE_REASON)),
                "{result:?}"
            );
            assert!(handle.auth.verify(old.expose()).await);
        }
    }

    mod reads_switch {
        use super::*;

        async fn switched(
            required: bool,
        ) -> (
            ServerHandle,
            Arc<forge_storage::test_support::MemorySettings>,
        ) {
            let settings = mem_settings();
            let handle = stopped_handle_over(
                Arc::clone(&settings) as Arc<dyn SettingsRepo>,
                Arc::new(MemoryCredentials::default()),
            )
            .await;
            handle
                .set_reads_require_auth(!required)
                .await
                .expect("set reads switch");
            handle
                .set_reads_require_auth(required)
                .await
                .expect("set reads switch");
            (handle, settings)
        }

        #[rstest]
        #[case::on(true)]
        #[case::off(false)]
        #[tokio::test]
        async fn applies_live(#[case] required: bool) {
            let (handle, _settings) = switched(required).await;

            assert_eq!(handle.reads_require_auth(), required);
        }

        #[rstest]
        #[case::on(true)]
        #[case::off(false)]
        #[tokio::test]
        async fn persists_choice(#[case] required: bool) {
            let (_handle, settings) = switched(required).await;

            let stored = ServerSettings::load(settings.as_ref())
                .await
                .expect("load settings");
            assert_eq!(stored.auth_required_for_reads, required);
        }

        #[tokio::test]
        async fn refused_store_keeps_live_value() {
            let settings = mem_settings();
            settings.fail_writes(true);
            let handle = stopped_handle_over(
                settings as Arc<dyn SettingsRepo>,
                Arc::new(MemoryCredentials::default()),
            )
            .await;
            let before = handle.reads_require_auth();

            let result = handle.set_reads_require_auth(!before).await;

            assert!(
                matches!(&result, Err(ServerError::Storage(reason)) if reason.to_string().contains(INJECTED_FAILURE_REASON)),
                "{result:?}"
            );
            assert_eq!(handle.reads_require_auth(), before);
        }
    }
}
