use crate::vocabulary::labels;
use forge_types::{IntegrationId, MessageRef, RecoverMutex, RecoverRwLock, UserText, VerbatimText};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::StreamExt;
use tokio::sync::{Notify, broadcast};
use tokio::task::JoinHandle;

use forge_events::{ConnectionState, EventPublisher};
use forge_net::Backoff;
use forge_platform_core::{
    AtomicConnectionState, AutoReconnectSwitch, AutoReconnectWatch, BuiltinControl, BuiltinStatus,
    CapabilityFlags, CollectionRevisions, ConnectionTransition, ControlFailure, ControlOutcome,
    CredentialState, HeaderAction, HealthDelta, HeroBadge, HeroBadgeTone, ReconnectingSession,
    SessionEnd, record_connection_failure, run_reconnect_loop,
};

use crate::catalog::{read_lock, write_lock};
use crate::catalog_revisions::CatalogRevisions;
use crate::catalog_sync::{CatalogFeeds, CatalogSink, prime_session, snapshot_catalog};
use crate::connect_failure::{connect_failure_message, credential_state_after};
use crate::endpoint::ObsEndpoint;
use crate::error::ObsError;
use crate::event_dispatch::{changes_content_rows_only, changes_option_lists, handle_obs_event};
use crate::health::{HealthSnapshot, make_health_channel};
use crate::mirror::ObsMirror;
use crate::obws_error::map_obws_error;
use crate::session::LiveSession;
use crate::stats_poll::spawn_stats_poll;
use crate::stream_output::StreamOutputFeed;
use crate::timing::ObsTiming;
use crate::vocabulary::messages;

const OBS_PLATFORM_ID: &str = crate::vocabulary::INTEGRATION_ID;

fn settle_connection_state(
    state: &AtomicConnectionState,
    publisher: &dyn EventPublisher,
    stream_output: &StreamOutputFeed,
    next: ConnectionState,
    transition: ConnectionTransition,
) {
    let announcement = state.advance(OBS_PLATFORM_ID, next, transition);
    stream_output.refresh();
    if let Some(event) = announcement {
        publisher.publish(event);
    }
}

struct AbortOnDrop(JoinHandle<()>);

impl AbortOnDrop {
    fn abort(&self) {
        self.0.abort();
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) type SessionSlot = Arc<tokio::sync::RwLock<Option<LiveSession>>>;

#[derive(Clone)]
struct ObsTarget {
    host: String,
    port: u16,
    password: Option<String>,
}

pub struct ObsClient {
    pub(crate) inner: SessionSlot,
    pub(crate) mirror: Arc<ObsMirror>,
    endpoint: String,
    state: Arc<AtomicConnectionState>,
    shutdown: Arc<tokio::sync::Mutex<Arc<Notify>>>,
    supervisor: Arc<std::sync::Mutex<Option<JoinHandle<()>>>>,
    connected_at: Arc<RwLock<Option<Instant>>>,
    obs_id: IntegrationId,
    obs_version: Arc<RwLock<Option<String>>>,
    obs_ws_version: Arc<RwLock<Option<String>>>,
    pub(crate) health_state: Arc<RwLock<HealthSnapshot>>,
    pub(crate) health_tx: broadcast::Sender<HealthDelta>,
    pub(crate) catalog_revisions: Arc<CatalogRevisions>,
    target: ObsTarget,
    publisher: Arc<dyn EventPublisher>,
    auto_reconnect: AutoReconnectSwitch,
    last_failure: Arc<RwLock<Option<MessageRef>>>,
    resync_nudge: Arc<Notify>,
    pub(crate) stream_output: StreamOutputFeed,
    timing: ObsTiming,
}

#[derive(Clone, Debug)]
pub struct ObsConnectConfig {
    pub endpoint: ObsEndpoint,
    pub timing: ObsTiming,
}

impl ObsClient {
    pub async fn connect(
        config: ObsConnectConfig,
        publisher: Arc<dyn EventPublisher>,
    ) -> Result<Self, ObsError> {
        let ObsConnectConfig { endpoint, timing } = config;
        let (host, port) = (endpoint.host.clone(), endpoint.port);

        let inner: SessionSlot = Arc::new(tokio::sync::RwLock::new(None));
        let state = Arc::new(AtomicConnectionState::new(ConnectionState::Connecting));
        let notify = Arc::new(Notify::new());
        let connected_at = Arc::new(RwLock::new(None::<Instant>));
        let obs_version = Arc::new(RwLock::new(None));
        let obs_ws_version = Arc::new(RwLock::new(None::<String>));
        let mirror = Arc::new(ObsMirror::default());

        let (health_tx, health_state) = make_health_channel();
        let catalog_revisions = Arc::new(CatalogRevisions::default());

        let stored_password = endpoint.password().map(str::to_owned);
        let auto_reconnect = AutoReconnectSwitch::new(true);
        let last_failure = Arc::new(RwLock::new(None::<MessageRef>));
        let resync_nudge = Arc::new(Notify::new());
        let stream_output = StreamOutputFeed::new(Arc::clone(&state), Arc::clone(&health_state));

        let client = Self {
            inner,
            endpoint: endpoint.url(),
            state,
            shutdown: Arc::new(tokio::sync::Mutex::new(Arc::clone(&notify))),
            supervisor: Arc::new(std::sync::Mutex::new(None)),
            connected_at,
            obs_id: crate::OBS_INTEGRATION.id,
            obs_version,
            obs_ws_version,
            health_state,
            health_tx,
            mirror,
            catalog_revisions,
            target: ObsTarget {
                host,
                port,
                password: stored_password,
            },
            publisher,
            auto_reconnect,
            last_failure,
            resync_nudge,
            stream_output,
            timing,
        };
        client.launch_supervisor(notify);
        Ok(client)
    }

    fn launch_supervisor(&self, shutdown: Arc<Notify>) {
        let ctx = SupervisorContext {
            inner: Arc::clone(&self.inner),
            state: Arc::clone(&self.state),
            shutdown,
            connected_at: Arc::clone(&self.connected_at),
            obs_version: Arc::clone(&self.obs_version),
            obs_ws_version: Arc::clone(&self.obs_ws_version),
            mirror: Arc::clone(&self.mirror),
            catalog_revisions: Arc::clone(&self.catalog_revisions),
            health_state: Arc::clone(&self.health_state),
            health_tx: self.health_tx.clone(),
            publisher: Arc::clone(&self.publisher),
            auto_reconnect: self.auto_reconnect.watch(),
            last_failure: Arc::clone(&self.last_failure),
            resync_nudge: Arc::clone(&self.resync_nudge),
            stream_output: self.stream_output.clone(),
            timing: self.timing,
        };
        let handle = tokio::spawn(run_supervisor(self.target.clone(), ctx));
        *self.supervisor.lock_recover() = Some(handle);
    }

    pub fn connection_state(&self) -> ConnectionState {
        self.state.load()
    }

    pub(crate) fn request_catalog_resync(&self) {
        self.resync_nudge.notify_one();
    }

    pub fn set_auto_reconnect(&self, enabled: bool) {
        self.auto_reconnect.set(enabled);
    }

    pub(crate) async fn active_session(&self) -> Result<LiveSession, ObsError> {
        let guard = self.inner.read().await;
        guard.clone().ok_or(ObsError::NotConnected)
    }
}

impl Drop for ObsClient {
    fn drop(&mut self) {
        if let Ok(shutdown) = self.shutdown.try_lock() {
            shutdown.notify_one();
        }
        if let Some(handle) = self.supervisor.lock_recover().take() {
            handle.abort();
        }
    }
}

impl BuiltinStatus for ObsClient {
    fn id(&self) -> &IntegrationId {
        &self.obs_id
    }

    fn display_name(&self) -> &str {
        "OBS Studio"
    }

    fn version(&self) -> Option<String> {
        read_lock(&self.obs_version).clone()
    }

    fn connection(&self) -> ConnectionState {
        self.connection_state()
    }

    fn connect_failure(&self) -> Option<MessageRef> {
        self.last_failure.read_recover().clone()
    }

    fn uptime(&self) -> Option<Duration> {
        self.connected_at.read_recover().map(|at| at.elapsed())
    }

    fn endpoint(&self) -> Option<UserText> {
        Some(VerbatimText::new(self.endpoint.as_str()).into())
    }

    fn capability_flags(&self) -> CapabilityFlags {
        CapabilityFlags {
            limited: false,
            label: None,
        }
    }

    fn header_actions(&self) -> Vec<HeaderAction> {
        vec![HeaderAction::Reconnect, HeaderAction::Settings]
    }

    fn credential_state(&self) -> CredentialState {
        credential_state_after(self.last_failure.read_recover().as_ref())
    }

    fn status_revisions(&self) -> Option<CollectionRevisions> {
        Some(self.state.status_revisions())
    }

    fn name_badges(&self) -> Vec<HeroBadge> {
        let Some(ws_version) = read_lock(&self.obs_ws_version).clone() else {
            return Vec::new();
        };
        let version = VerbatimText::new(ws_version);
        let label = match self.uptime() {
            Some(uptime) => MessageRef::new(labels::WS_BADGE_UPTIME)
                .with_arg("version", version)
                .with_arg(
                    "uptime",
                    VerbatimText::new(crate::health::format_duration_hm(uptime)),
                ),
            None => MessageRef::new(labels::WS_BADGE).with_arg("version", version),
        };
        vec![HeroBadge {
            label: label.into(),
            tone: HeroBadgeTone::Neutral,
            is_identifier: true,
        }]
    }
}

#[async_trait]
impl BuiltinControl for ObsClient {
    async fn reconnect(&self) -> ControlOutcome {
        let mut slot = self.shutdown.lock().await;
        let old_notify = slot.clone();
        old_notify.notify_one();
        let handle = self.supervisor.lock_recover().take();
        if let Some(h) = handle
            && let Err(error) = h.await
        {
            tracing::warn!(%error, "obs supervisor task ended abnormally");
        }

        let new_notify = Arc::new(Notify::new());
        *slot = Arc::clone(&new_notify);
        drop(slot);

        settle_connection_state(
            &self.state,
            &*self.publisher,
            &self.stream_output,
            ConnectionState::Connecting,
            ConnectionTransition::Expected,
        );
        clear_connected_at(&self.connected_at);
        record_connection_failure(&self.state, &self.last_failure, None);

        self.launch_supervisor(new_notify);

        Ok(())
    }

    async fn disconnect(&self) -> ControlOutcome {
        let slot = self.shutdown.lock().await;
        let notify = slot.clone();
        drop(slot);
        notify.notify_one();
        let handle = self.supervisor.lock_recover().take();
        if let Some(h) = handle
            && let Err(error) = h.await
        {
            tracing::warn!(%error, "obs supervisor task ended abnormally");
        }
        record_connection_failure(&self.state, &self.last_failure, None);
        settle_connection_state(
            &self.state,
            &*self.publisher,
            &self.stream_output,
            ConnectionState::Disconnected,
            ConnectionTransition::Expected,
        );
        Ok(())
    }

    async fn refresh_token(&self) -> ControlOutcome {
        Err(ControlFailure::Unsupported)
    }
}

struct SupervisorContext {
    inner: SessionSlot,
    state: Arc<AtomicConnectionState>,
    shutdown: Arc<Notify>,
    connected_at: Arc<RwLock<Option<Instant>>>,
    obs_version: Arc<RwLock<Option<String>>>,
    obs_ws_version: Arc<RwLock<Option<String>>>,
    mirror: Arc<ObsMirror>,
    catalog_revisions: Arc<CatalogRevisions>,
    health_state: Arc<RwLock<HealthSnapshot>>,
    health_tx: broadcast::Sender<HealthDelta>,
    publisher: Arc<dyn EventPublisher>,
    auto_reconnect: AutoReconnectWatch,
    last_failure: Arc<RwLock<Option<MessageRef>>>,
    resync_nudge: Arc<Notify>,
    stream_output: StreamOutputFeed,
    timing: ObsTiming,
}

pub const EVENT_BUFFER_CAPACITY: usize = 1024;

struct ObsSupervisor {
    target: ObsTarget,
    ctx: SupervisorContext,
}

impl ReconnectingSession for ObsSupervisor {
    async fn stop_requested(&self) {
        self.ctx.shutdown.notified().await;
    }

    fn retry_scheduled(&self, delay: Duration) {
        tracing::info!(
            host = %self.target.host,
            port = self.target.port,
            delay_ms = delay.as_millis(),
            "reconnecting to OBS"
        );
    }

    fn stopped_while_retrying(&self) {
        settle_connection_state(
            &self.ctx.state,
            &*self.ctx.publisher,
            &self.ctx.stream_output,
            ConnectionState::Disconnected,
            ConnectionTransition::Expected,
        );
    }

    fn auto_reconnect_turned_off(&self) {
        tracing::info!(host = %self.target.host, port = self.target.port, "OBS auto-reconnect is off; waiting for a manual connect");
        settle_connection_state(
            &self.ctx.state,
            &*self.ctx.publisher,
            &self.ctx.stream_output,
            ConnectionState::Disconnected,
            ConnectionTransition::Unexpected,
        );
    }

    async fn attempt(&mut self, reconnecting: bool) -> SessionEnd {
        let Self {
            target:
                ObsTarget {
                    ref host,
                    port,
                    ref password,
                },
            ctx:
                SupervisorContext {
                    ref inner,
                    ref state,
                    ref shutdown,
                    ref connected_at,
                    ref obs_version,
                    ref obs_ws_version,
                    ref mirror,
                    ref catalog_revisions,
                    ref health_state,
                    ref health_tx,
                    ref publisher,
                    ref mut auto_reconnect,
                    ref last_failure,
                    ref resync_nudge,
                    ref stream_output,
                    timing,
                },
        } = *self;

        settle_connection_state(
            state,
            &**publisher,
            stream_output,
            if reconnecting {
                ConnectionState::Reconnecting
            } else {
                ConnectionState::Connecting
            },
            ConnectionTransition::Unexpected,
        );
        tracing::debug!(host = %host, port, "attempting OBS connection");

        let connect_config = obws::client::ConnectConfig {
            host: host.as_str(),
            port,
            password: password.as_deref(),
            event_subscriptions: Some(required_event_subscriptions()),
            broadcast_capacity: EVENT_BUFFER_CAPACITY,
            connect_timeout: timing.connect_timeout,
            dangerous: None,
        };

        let attempt = tokio::select! {
            outcome = obws::Client::connect_with_config(connect_config) => outcome.map_err(|e| {
                let message = connect_failure_message(&e);
                (message, map_obws_error(e))
            }),
            () = shutdown.notified() => {
                settle_connection_state(state, &**publisher, stream_output, ConnectionState::Disconnected, ConnectionTransition::Expected);
                return SessionEnd::Stopped;
            }
        };

        let client = match attempt {
            Ok(client) => client,
            Err((message, ObsError::Authentication)) => {
                tracing::warn!(host = %host, port, "OBS authentication rejected");
                record_connection_failure(state, last_failure, Some(message));
                settle_connection_state(
                    state,
                    &**publisher,
                    stream_output,
                    ConnectionState::Disconnected,
                    ConnectionTransition::Unexpected,
                );
                publisher.publish(crate::events::make_connection_auth_failed(
                    "authentication rejected",
                ));
                return SessionEnd::Stopped;
            }
            Err((message, e)) => {
                tracing::debug!(host = %host, port, error = %e, "OBS connection attempt failed");
                record_connection_failure(state, last_failure, Some(message));
                return SessionEnd::AttemptFailed;
            }
        };

        let session = LiveSession::new(client, timing.request_timeout);
        let mut stream = match session.obs().events() {
            Ok(stream) => stream,
            Err(e) => {
                tracing::info!(
                    host = %host,
                    port,
                    error = %e,
                    "OBS closed the connection right after the handshake"
                );
                record_connection_failure(state, last_failure, Some(messages::connection_lost()));
                return SessionEnd::AttemptFailed;
            }
        };

        let sink = CatalogSink {
            mirror,
            health_state,
            health_tx,
        };
        let primed = tokio::select! {
            outcome = prime_session(
                &session,
                obs_version,
                obs_ws_version,
                &sink,
            ) => outcome,
            () = shutdown.notified() => {
                settle_connection_state(state, &**publisher, stream_output, ConnectionState::Disconnected, ConnectionTransition::Expected);
                return SessionEnd::Stopped;
            }
        };
        if let Err(e) = primed {
            tracing::info!(
                host = %host,
                port,
                error = %e,
                "OBS connection lost while loading its catalog"
            );
            record_connection_failure(
                state,
                last_failure,
                Some(match e {
                    ObsError::Timeout => messages::unresponsive(),
                    _ => messages::connection_lost(),
                }),
            );
            return SessionEnd::AttemptFailed;
        }

        inner.write().await.replace(session.clone());

        {
            let mut g = connected_at.write_recover();
            *g = Some(Instant::now());
        }

        record_connection_failure(state, last_failure, None);
        settle_connection_state(
            state,
            &**publisher,
            stream_output,
            ConnectionState::Connected,
            ConnectionTransition::Unexpected,
        );
        tracing::info!(host = %host, port, "connected to OBS");
        publisher.publish(crate::events::make_connection_connected());
        catalog_revisions.lists_changed();

        let feeds = CatalogFeeds {
            mirror: Arc::clone(mirror),
            catalog_revisions: Arc::clone(catalog_revisions),
            health_state: Arc::clone(health_state),
            health_tx: health_tx.clone(),
            stream_output: stream_output.clone(),
        };
        let stats_handle = AbortOnDrop(spawn_stats_poll(
            Arc::clone(inner),
            Arc::clone(resync_nudge),
            feeds.clone(),
            timing,
        ));

        let mut pending_resync: Option<AbortOnDrop> = None;

        loop {
            tokio::select! {
                () = shutdown.notified() => {
                    pending_resync.take();
                    stats_handle.abort();
                    inner.write().await.take();
                    clear_connected_at(connected_at);
                    *write_lock(obs_ws_version) = None;
                    settle_connection_state(state, &**publisher, stream_output, ConnectionState::Disconnected, ConnectionTransition::Expected);
                    catalog_revisions.lists_changed();
                    tracing::info!("OBS supervisor shutting down");
                    return SessionEnd::Stopped;
                }
                () = session.suspected() => {
                    tracing::warn!(host = %host, port, "OBS stopped answering requests; reconnecting");
                    record_connection_failure(state, last_failure, Some(messages::unresponsive()));
                    break;
                }
                item = stream.next() => match item {
                    Some(ev) => {
                        handle_obs_event(
                            &ev,
                            mirror,
                            health_state,
                            health_tx,
                            &**publisher,
                        );
                        stream_output.refresh();
                        if changes_option_lists(&ev) {
                            catalog_revisions.lists_changed();
                        } else if changes_content_rows_only(&ev) {
                            catalog_revisions.rows_changed();
                        }
                        if matches!(ev, obws::events::Event::CurrentSceneCollectionChanged { .. }) {
                            respawn_full_resync(&mut pending_resync, &session, &feeds);
                        }
                    }
                    None if session.obs().events().is_ok() => {
                        tracing::warn!("OBS events overflowed the buffer; resyncing the catalog");
                        respawn_full_resync(&mut pending_resync, &session, &feeds);
                    }
                    None => {
                        tracing::info!(host = %host, port, "OBS connection lost; reconnecting");
                        record_connection_failure(state, last_failure, Some(messages::connection_lost()));
                        break;
                    }
                },
            }
        }

        pending_resync.take();
        stats_handle.abort();
        inner.write().await.take();
        clear_connected_at(connected_at);
        *write_lock(obs_ws_version) = None;
        catalog_revisions.lists_changed();
        let retry = auto_reconnect.is_enabled();
        settle_connection_state(
            state,
            &**publisher,
            stream_output,
            if retry {
                ConnectionState::Reconnecting
            } else {
                ConnectionState::Disconnected
            },
            ConnectionTransition::Unexpected,
        );
        publisher.publish(crate::events::make_connection_disconnected(
            crate::vocabulary::fields::connection::reason::CONNECTION_LOST,
            None,
        ));
        SessionEnd::SessionLost
    }
}

async fn run_supervisor(target: ObsTarget, ctx: SupervisorContext) {
    let backoff = Backoff::new(
        ctx.timing.reconnect_base_delay,
        ctx.timing.reconnect_max_delay,
    );
    let auto_reconnect = ctx.auto_reconnect.clone();
    let mut supervisor = ObsSupervisor { target, ctx };
    run_reconnect_loop(&mut supervisor, backoff, auto_reconnect).await;
}

fn respawn_full_resync(
    pending: &mut Option<AbortOnDrop>,
    session: &LiveSession,
    feeds: &CatalogFeeds,
) {
    pending.take();
    let session = session.clone();
    let CatalogFeeds {
        mirror,
        catalog_revisions,
        health_state,
        health_tx,
        stream_output,
    } = feeds.clone();
    *pending = Some(AbortOnDrop(tokio::spawn(async move {
        let sink = CatalogSink {
            mirror: &mirror,
            health_state: &health_state,
            health_tx: &health_tx,
        };
        if let Err(e) = snapshot_catalog(&session, &sink).await {
            tracing::debug!(error = %e, "OBS catalog resync interrupted");
        }
        catalog_revisions.lists_changed();
        stream_output.refresh();
    })));
}

fn required_event_subscriptions() -> obws::requests::EventSubscription {
    use obws::requests::EventSubscription as Sub;
    Sub::SCENES
        | Sub::CONFIG
        | Sub::OUTPUTS
        | Sub::SCENE_ITEMS
        | Sub::TRANSITIONS
        | Sub::UI
        | Sub::INPUTS
        | Sub::FILTERS
}

fn clear_connected_at(connected_at: &RwLock<Option<Instant>>) {
    {
        let mut g = connected_at.write_recover();
        *g = None;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use forge_events::test_support::{CapturingPublisher, NullPublisher};
    use obws::events::Event as ObsEvent;
    use rstest::rstest;

    use crate::source::SourceInfo;

    const UNROUTABLE_LOOPBACK_PORT: u16 = 0;

    pub(crate) async fn stopped_client() -> ObsClient {
        let client = ObsClient::connect(
            ObsConnectConfig {
                endpoint: ObsEndpoint::new("127.0.0.1", UNROUTABLE_LOOPBACK_PORT, ""),
                timing: ObsTiming::default(),
            },
            Arc::new(NullPublisher),
        )
        .await
        .expect("client constructed");
        client.disconnect().await.expect("supervisor stopped");
        client
    }

    fn last_payload(publisher: &CapturingPublisher, field: &str) -> Option<serde_json::Value> {
        publisher
            .events()
            .last()
            .map(|event| event.payload[field].clone())
    }

    fn row(name: &str, kind: Option<&str>) -> SourceInfo {
        SourceInfo {
            name: name.to_owned(),
            visible: true,
            locked: false,
            audio_db: None,
            kind: kind.map(str::to_owned),
        }
    }

    struct EventHarness {
        mirror: ObsMirror,
        health: RwLock<HealthSnapshot>,
        health_tx: broadcast::Sender<HealthDelta>,
        publisher: CapturingPublisher,
    }

    impl EventHarness {
        fn new() -> Self {
            let (health_tx, _) = broadcast::channel(16);
            Self {
                mirror: ObsMirror::default(),
                health: RwLock::new(HealthSnapshot::default()),
                health_tx,
                publisher: CapturingPublisher::default(),
            }
        }

        fn with_source(self, scene: &str, source: &str, item_id: i64) -> Self {
            self.mirror.edit(|catalog| {
                catalog
                    .sources
                    .entry(scene.to_owned())
                    .or_default()
                    .push(row(source, None));
            });
            self.mirror.remember_item(scene, item_id, source);
            self
        }

        fn with_kinded_source(self, scene: &str, source: &str, kind: &str) -> Self {
            self.mirror.edit(|catalog| {
                catalog
                    .sources
                    .entry(scene.to_owned())
                    .or_default()
                    .push(row(source, Some(kind)));
            });
            self
        }

        fn with_both_scene_pointers_at(self, scene: &str) -> Self {
            {
                let mut catalog = self.mirror.write_for_test();
                catalog.current_scene = Some(scene.to_owned());
                catalog.current_preview_scene = Some(scene.to_owned());
            }
            self
        }

        fn source_kind(&self, scene: &str, source: &str) -> Option<String> {
            self.mirror.read(|catalog| {
                catalog
                    .sources
                    .get(scene)?
                    .iter()
                    .find(|s| s.name == source)?
                    .kind
                    .clone()
            })
        }

        fn feed(&self, ev: &ObsEvent) {
            handle_obs_event(
                ev,
                &self.mirror,
                &self.health,
                &self.health_tx,
                &self.publisher,
            );
        }

        fn source_flags(&self, scene: &str, source: &str) -> Option<(bool, bool)> {
            self.mirror.read(|catalog| {
                catalog
                    .sources
                    .get(scene)?
                    .iter()
                    .find(|s| s.name == source)
                    .map(|s| (s.visible, s.locked))
            })
        }

        fn scene_pointers(&self) -> (Option<String>, Option<String>) {
            let catalog = self.mirror.write_for_test();
            (
                catalog.current_scene.clone(),
                catalog.current_preview_scene.clone(),
            )
        }

        fn visibility_changes(&self) -> usize {
            self.publisher
                .kinds()
                .iter()
                .filter(|kind| kind.as_str() == "obs.source.visibility_changed")
                .count()
        }
    }

    fn scene_id(name: &str) -> obws::responses::scenes::SceneId {
        obws::responses::scenes::SceneId {
            name: name.to_owned(),
            ..Default::default()
        }
    }

    fn source_id(name: &str) -> obws::responses::sources::SourceId {
        obws::responses::sources::SourceId {
            name: name.to_owned(),
            ..Default::default()
        }
    }

    fn input_id(name: &str) -> obws::responses::inputs::InputId {
        obws::responses::inputs::InputId {
            name: name.to_owned(),
            ..Default::default()
        }
    }

    fn enable_state_changed(scene: &str, item_id: u64, enabled: bool) -> ObsEvent {
        ObsEvent::SceneItemEnableStateChanged {
            scene: scene_id(scene),
            item_id,
            enabled,
        }
    }

    fn scene_item_created(scene: &str, source: &str, item_id: u64) -> ObsEvent {
        ObsEvent::SceneItemCreated {
            scene: scene_id(scene),
            source: source_id(source),
            item_id,
            index: 0,
        }
    }

    #[tokio::test]
    async fn status_revision_moves_when_connection_state_changes() {
        let client = stopped_client().await;
        let mut revisions = client
            .status_revisions()
            .expect("obs declares a status signal");

        client.state.store(ConnectionState::Connected);

        assert!(futures_util::FutureExt::now_or_never(revisions.changed()).is_some());
    }

    mod handle_obs_event {
        use super::*;

        #[test]
        fn visibility_change_updates_row() {
            let h = EventHarness::new().with_source("Gameplay", "Webcam", 42);

            h.feed(&enable_state_changed("Gameplay", 42, false));

            assert_eq!(h.source_flags("Gameplay", "Webcam"), Some((false, false)));
        }

        #[test]
        fn visibility_change_publishes_source_event() {
            let h = EventHarness::new().with_source("Gameplay", "Webcam", 42);

            h.feed(&enable_state_changed("Gameplay", 42, false));

            assert_eq!(
                (
                    h.publisher.kinds(),
                    last_payload(&h.publisher, "source_name")
                ),
                (
                    vec!["obs.source.visibility_changed".to_owned()],
                    Some(serde_json::json!("Webcam"))
                )
            );
        }

        #[test]
        fn lock_change_updates_row() {
            let h = EventHarness::new().with_source("Gameplay", "Webcam", 42);

            h.feed(&ObsEvent::SceneItemLockStateChanged {
                scene: scene_id("Gameplay"),
                item_id: 42,
                locked: true,
            });

            assert_eq!(h.source_flags("Gameplay", "Webcam"), Some((true, true)));
        }

        #[test]
        fn lock_change_publishes_source_event() {
            let h = EventHarness::new().with_source("Gameplay", "Webcam", 42);

            h.feed(&ObsEvent::SceneItemLockStateChanged {
                scene: scene_id("Gameplay"),
                item_id: 42,
                locked: true,
            });

            assert_eq!(h.publisher.kinds(), vec!["obs.source.lock_changed"]);
        }

        #[test]
        fn ignores_uncached_item_id() {
            let h = EventHarness::new().with_source("Gameplay", "Webcam", 42);

            h.feed(&enable_state_changed("Gameplay", 99, false));

            assert_eq!(
                (
                    h.source_flags("Gameplay", "Webcam"),
                    h.publisher.kinds().len()
                ),
                (Some((true, false)), 0)
            );
        }

        #[test]
        fn resolves_item_id_after_creation() {
            let h = EventHarness::new();
            h.feed(&scene_item_created("Gameplay", "Webcam", 42));

            h.feed(&enable_state_changed("Gameplay", 42, false));

            assert_eq!(h.visibility_changes(), 1);
        }

        #[test]
        fn forgets_item_id_after_removal() {
            let h = EventHarness::new();
            h.feed(&scene_item_created("Gameplay", "Webcam", 42));
            h.feed(&ObsEvent::SceneItemRemoved {
                scene: scene_id("Gameplay"),
                source: source_id("Webcam"),
                item_id: 42,
            });

            h.feed(&enable_state_changed("Gameplay", 42, true));

            assert_eq!(h.visibility_changes(), 0);
        }

        #[rstest]
        #[case::changing(ObsEvent::CurrentSceneCollectionChanging { name: "Collab".to_owned() })]
        #[case::changed(ObsEvent::CurrentSceneCollectionChanged { name: "Collab".to_owned() })]
        fn collection_switch_forgets_item_ids(#[case] switch: ObsEvent) {
            let h = EventHarness::new()
                .with_source("Gameplay", "Webcam", 7)
                .with_source("BRB", "Logo", 3);

            h.feed(&switch);

            assert_eq!(
                (
                    h.mirror.item_id("Gameplay", "Webcam"),
                    h.mirror.item_id("BRB", "Logo")
                ),
                (None, None)
            );
        }

        #[test]
        fn input_rename_rekeys_item_id() {
            let h = EventHarness::new().with_source("Gameplay", "Mic", 42);
            h.feed(&ObsEvent::InputNameChanged {
                uuid: Default::default(),
                old_name: "Mic".to_owned(),
                new_name: "Studio Mic".to_owned(),
            });

            h.feed(&enable_state_changed("Gameplay", 42, false));

            assert_eq!(
                last_payload(&h.publisher, "source_name"),
                Some(serde_json::json!("Studio Mic"))
            );
        }

        #[test]
        fn input_removal_evicts_item_ids_in_every_scene() {
            let h = EventHarness::new()
                .with_source("Gameplay", "Mic", 42)
                .with_source("BRB", "Mic", 43);
            h.feed(&ObsEvent::InputRemoved {
                id: input_id("Mic"),
            });

            h.feed(&enable_state_changed("Gameplay", 42, false));
            h.feed(&enable_state_changed("BRB", 43, false));

            assert_eq!(h.visibility_changes(), 0);
        }

        #[test]
        fn created_item_inherits_known_source_kind() {
            // Why: the kind lookup walks a HashMap of scenes; repeating with fresh maps catches a lookup that depends on iteration order.
            for _ in 0..64 {
                let h = EventHarness::new()
                    .with_kinded_source("Gameplay", "Mic", "wasapi_input_capture")
                    .with_kinded_source("Starting", "Overlay", "browser_source");

                h.feed(&scene_item_created("BRB", "Mic", 43));

                assert_eq!(
                    h.source_kind("BRB", "Mic").as_deref(),
                    Some("wasapi_input_capture"),
                );
            }
        }

        #[test]
        fn scene_rename_moves_item_ids_to_new_name() {
            let h = EventHarness::new().with_source("Gameplay", "Webcam", 42);
            h.feed(&ObsEvent::SceneNameChanged {
                uuid: Default::default(),
                old_name: "Gameplay".to_owned(),
                new_name: "Live".to_owned(),
            });

            h.feed(&enable_state_changed("Live", 42, false));

            assert_eq!(
                (
                    last_payload(&h.publisher, "scene_name"),
                    h.source_flags("Live", "Webcam")
                ),
                (Some(serde_json::json!("Live")), Some((false, false)))
            );
        }

        #[test]
        fn scene_rename_forgets_old_name() {
            let h = EventHarness::new().with_source("Gameplay", "Webcam", 42);
            h.feed(&ObsEvent::SceneNameChanged {
                uuid: Default::default(),
                old_name: "Gameplay".to_owned(),
                new_name: "Live".to_owned(),
            });

            h.feed(&enable_state_changed("Gameplay", 42, false));

            assert_eq!(h.visibility_changes(), 0);
        }

        #[test]
        fn scene_rename_moves_scene_pointers() {
            let h = EventHarness::new()
                .with_source("Gameplay", "Webcam", 42)
                .with_both_scene_pointers_at("Gameplay");

            h.feed(&ObsEvent::SceneNameChanged {
                uuid: Default::default(),
                old_name: "Gameplay".to_owned(),
                new_name: "Live".to_owned(),
            });

            assert_eq!(
                h.scene_pointers(),
                (Some("Live".to_owned()), Some("Live".to_owned()))
            );
        }

        #[test]
        fn other_scene_rename_keeps_pointers() {
            let h = EventHarness::new()
                .with_source("Gameplay", "Webcam", 42)
                .with_both_scene_pointers_at("Gameplay");

            h.feed(&ObsEvent::SceneNameChanged {
                uuid: Default::default(),
                old_name: "BRB".to_owned(),
                new_name: "Break".to_owned(),
            });

            assert_eq!(
                h.scene_pointers(),
                (Some("Gameplay".to_owned()), Some("Gameplay".to_owned()))
            );
        }

        #[test]
        fn other_scene_removal_keeps_pointers() {
            let h = EventHarness::new()
                .with_source("Gameplay", "Webcam", 42)
                .with_source("BRB", "Logo", 43)
                .with_both_scene_pointers_at("Gameplay");

            h.feed(&ObsEvent::SceneRemoved {
                id: scene_id("BRB"),
                is_group: false,
            });

            assert_eq!(
                h.scene_pointers(),
                (Some("Gameplay".to_owned()), Some("Gameplay".to_owned()))
            );
        }

        #[test]
        fn scene_removal_clears_pointers_at_it() {
            let h = EventHarness::new()
                .with_source("Gameplay", "Webcam", 42)
                .with_both_scene_pointers_at("Gameplay");

            h.feed(&ObsEvent::SceneRemoved {
                id: scene_id("Gameplay"),
                is_group: false,
            });

            assert_eq!(h.scene_pointers(), (None, None));
        }

        #[test]
        fn scene_removal_forgets_its_item_ids() {
            let h = EventHarness::new().with_source("Gameplay", "Webcam", 42);
            h.feed(&ObsEvent::SceneRemoved {
                id: scene_id("Gameplay"),
                is_group: false,
            });

            h.feed(&enable_state_changed("Gameplay", 42, false));

            assert_eq!(h.visibility_changes(), 0);
        }
    }

    #[rstest]
    #[case::disconnected(ConnectionState::Disconnected, false)]
    #[case::connected(ConnectionState::Connected, true)]
    #[tokio::test]
    async fn row_actions_follow_connection(
        #[case] state: ConnectionState,
        #[case] connected: bool,
    ) {
        use forge_platform_core::{BuiltinContent, DetailSection, TrailingToken};
        use forge_types::Variant;

        let client = stopped_client().await;
        {
            let mut catalog = client.mirror.write_for_test();
            catalog.scenes = vec!["Gameplay".to_owned(), "BRB".to_owned()];
            catalog.current_scene = Some("Gameplay".to_owned());
            catalog
                .sources
                .insert("Gameplay".to_owned(), vec![row("Cam", Some("v4l2_input"))]);
        }
        client.state.store(state);

        let sections = client.sections();
        let DetailSection::TwoColumnLists { left, right } = &sections[0] else {
            panic!("expected TwoColumnLists");
        };
        let toggle_scenes: Vec<&Variant> = right.items[0]
            .trailing
            .iter()
            .filter_map(|t| match t {
                TrailingToken::ActionIcon { step, .. } => step.config.get("scene"),
                _ => None,
            })
            .collect();
        let expected_toggles = if connected { 2 } else { 0 };
        assert_eq!(
            (left.items[1].on_click.is_some(), toggle_scenes),
            (
                connected,
                vec![&Variant::String("Gameplay".to_owned()); expected_toggles]
            )
        );
    }

    mod changes_option_lists {
        use super::*;

        #[test]
        fn classifies_events_by_what_they_change() {
            let events = [
                (
                    "scene_created",
                    ObsEvent::SceneCreated {
                        id: scene_id("Intro"),
                        is_group: false,
                    },
                    true,
                    false,
                ),
                (
                    "scene_removed",
                    ObsEvent::SceneRemoved {
                        id: scene_id("Intro"),
                        is_group: false,
                    },
                    true,
                    false,
                ),
                (
                    "scene_renamed",
                    ObsEvent::SceneNameChanged {
                        uuid: Default::default(),
                        old_name: "Intro".to_owned(),
                        new_name: "Opening".to_owned(),
                    },
                    true,
                    false,
                ),
                (
                    "scene_list_changed",
                    ObsEvent::SceneListChanged { scenes: Vec::new() },
                    true,
                    false,
                ),
                (
                    "program_scene_changed",
                    ObsEvent::CurrentProgramSceneChanged {
                        id: scene_id("Gameplay"),
                    },
                    true,
                    false,
                ),
                (
                    "input_created",
                    ObsEvent::InputCreated {
                        id: input_id("Mic"),
                        kind: "pulse_input_capture".to_owned(),
                        unversioned_kind: "pulse_input_capture".to_owned(),
                        caps: Default::default(),
                        settings: serde_json::Value::Null,
                        default_settings: serde_json::Value::Null,
                    },
                    true,
                    false,
                ),
                (
                    "input_removed",
                    ObsEvent::InputRemoved {
                        id: input_id("Mic"),
                    },
                    true,
                    false,
                ),
                (
                    "input_renamed",
                    ObsEvent::InputNameChanged {
                        uuid: Default::default(),
                        old_name: "Mic".to_owned(),
                        new_name: "Studio Mic".to_owned(),
                    },
                    true,
                    false,
                ),
                (
                    "scene_item_created",
                    scene_item_created("Gameplay", "Mic", 1),
                    true,
                    false,
                ),
                (
                    "scene_item_removed",
                    ObsEvent::SceneItemRemoved {
                        scene: scene_id("Gameplay"),
                        source: source_id("Mic"),
                        item_id: 1,
                    },
                    true,
                    false,
                ),
                (
                    "scene_item_enabled",
                    enable_state_changed("Gameplay", 1, false),
                    true,
                    false,
                ),
                (
                    "transition_changed",
                    ObsEvent::CurrentSceneTransitionChanged {
                        id: obws::responses::transitions::TransitionId {
                            name: "Fade".to_owned(),
                            ..Default::default()
                        },
                    },
                    true,
                    false,
                ),
                (
                    "profile_changed",
                    ObsEvent::CurrentProfileChanged {
                        name: "Collab".to_owned(),
                    },
                    true,
                    false,
                ),
                (
                    "profile_list_changed",
                    ObsEvent::ProfileListChanged {
                        profiles: vec!["Default".to_owned()],
                    },
                    true,
                    false,
                ),
                (
                    "collection_changed",
                    ObsEvent::CurrentSceneCollectionChanged {
                        name: "Collab".to_owned(),
                    },
                    true,
                    false,
                ),
                (
                    "collection_list_changed",
                    ObsEvent::SceneCollectionListChanged {
                        collections: vec!["Default".to_owned()],
                    },
                    true,
                    false,
                ),
                (
                    "preview_scene_changed",
                    ObsEvent::CurrentPreviewSceneChanged {
                        id: scene_id("BRB"),
                    },
                    false,
                    true,
                ),
                (
                    "lock_changed",
                    ObsEvent::SceneItemLockStateChanged {
                        scene: scene_id("Gameplay"),
                        item_id: 1,
                        locked: true,
                    },
                    false,
                    true,
                ),
                (
                    "mute_changed",
                    ObsEvent::InputMuteStateChanged {
                        id: input_id("Mic"),
                        muted: true,
                    },
                    false,
                    false,
                ),
                (
                    "volume_changed",
                    ObsEvent::InputVolumeChanged {
                        id: input_id("Mic"),
                        mul: 0.5,
                        db: -6.0,
                    },
                    false,
                    false,
                ),
                (
                    "studio_mode_changed",
                    ObsEvent::StudioModeStateChanged { enabled: true },
                    false,
                    false,
                ),
                (
                    "collection_changing",
                    ObsEvent::CurrentSceneCollectionChanging {
                        name: "Collab".to_owned(),
                    },
                    false,
                    false,
                ),
            ];
            let classified: Vec<(&str, bool, bool)> = events
                .iter()
                .map(|(label, event, _, _)| {
                    (
                        *label,
                        changes_option_lists(event),
                        changes_content_rows_only(event),
                    )
                })
                .collect();

            let expected: Vec<(&str, bool, bool)> = events
                .iter()
                .map(|(label, _, lists, rows)| (*label, *lists, *rows))
                .collect();
            assert_eq!(classified, expected);
        }
    }

    #[tokio::test]
    async fn resolve_lists_sources_of_picked_scene_when_connected() {
        use forge_platform_core::{BuiltinOptionSource, OptionListId, QuickActionFieldValue};

        let client = stopped_client().await;
        {
            let mut catalog = client.mirror.write_for_test();
            catalog.scenes = vec!["Gameplay".to_owned(), "BRB".to_owned()];
            catalog.current_scene = Some("Gameplay".to_owned());
            catalog
                .sources
                .insert("Gameplay".to_owned(), vec![row("Webcam", None)]);
            catalog
                .sources
                .insert("BRB".to_owned(), vec![row("Logo", None)]);
        }
        client.state.store(ConnectionState::Connected);
        let values = std::collections::BTreeMap::from([(
            crate::option_source::SCENE_FIELD.to_owned(),
            QuickActionFieldValue::Text("BRB".to_owned()),
        )]);

        let listed: Vec<String> = client
            .resolve(
                &OptionListId::new(crate::vocabulary::option_lists::SOURCE_LIST),
                &values,
            )
            .await
            .unwrap()
            .into_iter()
            .map(|e| e.value)
            .collect();

        assert_eq!(listed, vec!["Logo".to_owned()]);
    }
}
