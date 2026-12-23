use std::sync::{Arc, OnceLock, RwLock};

use tokio::sync::{Notify, broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use forge_events::EventPublisher;
use forge_platform_core::{
    AtomicConnectionState, AutoReconnectSwitch, ConnectionState, HealthDelta,
};
use forge_storage::CredentialsRepo;
use forge_types::{IntegrationId, MessageRef, RecoverMutex};

use crate::error::VTubeError;
use crate::health::{HealthSnapshot, make_health_channel};
use crate::timing::VTubeTiming;
use crate::vts::endpoint::{DEFAULT_VTS_HOST, DEFAULT_VTS_PORT, endpoint_url};
use crate::vts::request::{PendingRequest, ReqTxSlot, round_trip};
use crate::vts::socket::{TransportLayer, bare_transport};

pub(crate) const VTUBE_PLATFORM_ID: &str = crate::vocabulary::INTEGRATION_ID;

#[derive(Debug, Clone)]
pub struct VTubeConfig {
    pub endpoint: String,
}

impl Default for VTubeConfig {
    fn default() -> Self {
        Self {
            endpoint: endpoint_url(DEFAULT_VTS_HOST, DEFAULT_VTS_PORT),
        }
    }
}

pub(crate) struct HealthHub {
    pub(crate) state: Arc<RwLock<HealthSnapshot>>,
    pub(crate) tx: broadcast::Sender<HealthDelta>,
}

pub(crate) struct ContentHub {
    pub(crate) state: Arc<RwLock<crate::content::ContentSnapshot>>,
    pub(crate) notifier: crate::content::ContentNotifier,
}

struct SideTasks {
    content: std::sync::Mutex<Option<JoinHandle<()>>>,
    catalog_metrics: std::sync::Mutex<Option<JoinHandle<()>>>,
    version: std::sync::Mutex<Option<JoinHandle<()>>>,
}

impl SideTasks {
    fn new(
        content: Option<JoinHandle<()>>,
        catalog_metrics: Option<JoinHandle<()>>,
        version: Option<JoinHandle<()>>,
    ) -> Self {
        Self {
            content: std::sync::Mutex::new(content),
            catalog_metrics: std::sync::Mutex::new(catalog_metrics),
            version: std::sync::Mutex::new(version),
        }
    }

    fn abort_all(&self) {
        for task in [&self.content, &self.catalog_metrics, &self.version] {
            if let Some(h) = task.lock_recover().take() {
                h.abort();
            }
        }
    }
}

pub(crate) struct Supervision {
    pub(crate) lifecycle: tokio::sync::Mutex<()>,
    shutdown: tokio::sync::Mutex<Arc<Notify>>,
    task: std::sync::Mutex<Option<JoinHandle<()>>>,
    pub(crate) publisher: Arc<dyn EventPublisher>,
    creds: Arc<dyn CredentialsRepo>,
    connected_notifier: mpsc::UnboundedSender<()>,
    transport_layer: TransportLayer,
}

impl Supervision {
    fn new(
        shutdown: Arc<Notify>,
        publisher: Arc<dyn EventPublisher>,
        creds: Arc<dyn CredentialsRepo>,
        connected_notifier: mpsc::UnboundedSender<()>,
        transport_layer: TransportLayer,
    ) -> Self {
        Self {
            lifecycle: tokio::sync::Mutex::new(()),
            shutdown: tokio::sync::Mutex::new(shutdown),
            task: std::sync::Mutex::new(None),
            publisher,
            creds,
            connected_notifier,
            transport_layer,
        }
    }

    pub(crate) async fn stop(&self) {
        let notify = self.shutdown.lock().await.clone();
        notify.notify_one();
        self.join().await;
    }

    pub(crate) async fn stop_for_restart(&self) -> Arc<Notify> {
        let fresh = Arc::new(Notify::new());
        {
            let mut slot = self.shutdown.lock().await;
            let old = std::mem::replace(&mut *slot, Arc::clone(&fresh));
            old.notify_one();
        }
        self.join().await;
        fresh
    }

    async fn join(&self) {
        let handle = self.task.lock_recover().take();
        if let Some(h) = handle
            && let Err(error) = h.await
        {
            tracing::warn!(%error, "vtube supervisor task ended abnormally");
        }
    }

    fn install(&self, handle: JoinHandle<()>) {
        *self.task.lock_recover() = Some(handle);
    }

    fn release(&self) {
        if let Ok(notify) = self.shutdown.try_lock() {
            notify.notify_one();
        }
        if let Some(handle) = self.task.lock_recover().take() {
            handle.abort();
        }
    }

    #[cfg(test)]
    pub(crate) async fn stop_notifier(&self) -> Arc<Notify> {
        self.shutdown.lock().await.clone()
    }

    #[cfg(test)]
    pub(crate) fn install_task(&self, handle: JoinHandle<()>) {
        self.install(handle);
    }

    #[cfg(test)]
    pub(crate) fn take_task(&self) -> Option<JoinHandle<()>> {
        self.task.lock_recover().take()
    }

    #[cfg(test)]
    pub(crate) fn has_task(&self) -> bool {
        self.task.lock_recover().is_some()
    }
}

pub struct VTubeClient {
    pub(crate) config: VTubeConfig,
    pub(crate) vtube_id: IntegrationId,
    pub(crate) state: Arc<AtomicConnectionState>,
    pub(crate) connected_at: Arc<RwLock<Option<Instant>>>,
    pub(crate) vtube_version: Arc<OnceLock<String>>,
    pub(crate) req_tx: ReqTxSlot,
    pub(crate) health: HealthHub,
    pub(crate) content: ContentHub,
    side_tasks: SideTasks,
    pub(crate) auto_reconnect: AutoReconnectSwitch,
    pub(crate) last_failure: Arc<RwLock<Option<MessageRef>>>,
    pub(crate) timing: VTubeTiming,
    pub(crate) supervision: Supervision,
}

impl VTubeClient {
    pub fn connect(
        cfg: VTubeConfig,
        publisher: Arc<dyn EventPublisher>,
        creds: Arc<dyn CredentialsRepo>,
    ) -> Self {
        Self::connect_with_auto_reconnect(cfg, publisher, creds, true)
    }

    pub fn connect_with_timing(
        cfg: VTubeConfig,
        publisher: Arc<dyn EventPublisher>,
        creds: Arc<dyn CredentialsRepo>,
        timing: VTubeTiming,
    ) -> Self {
        Self::start(cfg, publisher, creds, true, timing, bare_transport())
    }

    pub(crate) fn connect_with_auto_reconnect(
        cfg: VTubeConfig,
        publisher: Arc<dyn EventPublisher>,
        creds: Arc<dyn CredentialsRepo>,
        auto_reconnect: bool,
    ) -> Self {
        Self::start(
            cfg,
            publisher,
            creds,
            auto_reconnect,
            VTubeTiming::default(),
            bare_transport(),
        )
    }

    fn start(
        cfg: VTubeConfig,
        publisher: Arc<dyn EventPublisher>,
        creds: Arc<dyn CredentialsRepo>,
        auto_reconnect: bool,
        timing: VTubeTiming,
        transport_layer: TransportLayer,
    ) -> Self {
        let state = Arc::new(AtomicConnectionState::new(ConnectionState::Connecting));
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let req_tx_slot: ReqTxSlot = Arc::new(tokio::sync::Mutex::new(req_tx));
        let vtube_version = Arc::new(OnceLock::<String>::new());
        let (health_tx, health_state) = make_health_channel();
        let catalog_signal = crate::catalog::CatalogSignal::default();
        let content_state = Arc::new(RwLock::new(crate::content::ContentSnapshot {
            signal: catalog_signal,
            ..crate::content::ContentSnapshot::default()
        }));
        let (content_notifier, content_changed_rx, items_changed_rx) =
            crate::content::ContentNotifier::new();
        let (connected_tx, connected_rx) = mpsc::unbounded_channel::<()>();
        let shutdown = Arc::new(Notify::new());

        let side_tasks = SideTasks::new(
            Some(crate::content::spawn_content_task(
                Arc::clone(&content_state),
                Arc::clone(&req_tx_slot),
                content_changed_rx,
                content_notifier.items_changed_sender(),
            )),
            Some(crate::content::spawn_catalog_metrics_task(
                Arc::clone(&content_state),
                Arc::clone(&health_state),
                Arc::clone(&state),
                Arc::clone(&req_tx_slot),
                health_tx.clone(),
                items_changed_rx,
            )),
            Some(crate::content::spawn_version_fetch(
                Arc::clone(&req_tx_slot),
                Arc::clone(&vtube_version),
                Arc::clone(&state),
                connected_rx,
            )),
        );

        let client = Self {
            config: cfg,
            vtube_id: crate::VTUBE_INTEGRATION.id,
            state,
            connected_at: Arc::new(RwLock::new(None)),
            vtube_version,
            req_tx: req_tx_slot,
            health: HealthHub {
                state: health_state,
                tx: health_tx,
            },
            content: ContentHub {
                state: content_state,
                notifier: content_notifier,
            },
            side_tasks,
            auto_reconnect: AutoReconnectSwitch::new(auto_reconnect),
            last_failure: Arc::new(RwLock::new(None::<MessageRef>)),
            timing,
            supervision: Supervision::new(
                Arc::clone(&shutdown),
                publisher,
                creds,
                connected_tx,
                transport_layer,
            ),
        };
        client.launch_supervisor(shutdown, req_rx);
        client
    }

    pub(crate) fn launch_supervisor(
        &self,
        shutdown: Arc<Notify>,
        req_rx: mpsc::UnboundedReceiver<PendingRequest>,
    ) {
        let ctx = crate::supervisor::SupervisorContext {
            endpoint: self.config.endpoint.clone(),
            state: Arc::clone(&self.state),
            shutdown,
            connected_at: Arc::clone(&self.connected_at),
            publisher: Arc::clone(&self.supervision.publisher),
            creds: Arc::clone(&self.supervision.creds),
            req_rx,
            health_state: Arc::clone(&self.health.state),
            health_tx: self.health.tx.clone(),
            content_notifier: self.content.notifier.clone(),
            catalog_signal: self.catalog_signal(),
            connected_notifier: self.supervision.connected_notifier.clone(),
            auto_reconnect: self.auto_reconnect.watch(),
            last_failure: Arc::clone(&self.last_failure),
            timing: self.timing,
            transport_layer: Arc::clone(&self.supervision.transport_layer),
        };
        self.supervision
            .install(tokio::spawn(crate::supervisor::run_supervisor(ctx)));
    }

    pub(crate) fn connection_state(&self) -> ConnectionState {
        self.state.load()
    }

    pub fn set_auto_reconnect(&self, enabled: bool) {
        self.auto_reconnect.set(enabled);
    }

    pub fn auto_reconnect_enabled(&self) -> bool {
        self.auto_reconnect.is_enabled()
    }

    pub(crate) async fn send_json_request(
        &self,
        msg_type: &str,
        data: serde_json::Value,
    ) -> Result<serde_json::Value, VTubeError> {
        if !self.state.load().is_connected() {
            return Err(VTubeError::NotConnected);
        }
        let req_tx = self.req_tx.lock().await.clone();
        round_trip(&req_tx, msg_type, data, self.timing.request_timeout).await
    }

    pub async fn shutdown(&self) {
        let _lifecycle = self.supervision.lifecycle.lock().await;
        self.side_tasks.abort_all();
        self.supervision.stop().await;
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(endpoint: impl Into<String>) -> Self {
        let (health_tx, health_state) = make_health_channel();
        let (req_tx, _) = mpsc::unbounded_channel::<PendingRequest>();
        let (connected_notifier, _) = mpsc::unbounded_channel::<()>();
        let publisher = tests::CapturingPublisher::shared();
        let creds = tests::MockCreds::new().creds();
        Self {
            config: VTubeConfig {
                endpoint: endpoint.into(),
            },
            vtube_id: IntegrationId::new(VTUBE_PLATFORM_ID),
            state: Arc::new(AtomicConnectionState::new(ConnectionState::Disconnected)),
            connected_at: Arc::new(RwLock::new(None)),
            vtube_version: Arc::new(OnceLock::new()),
            req_tx: Arc::new(tokio::sync::Mutex::new(req_tx)),
            health: HealthHub {
                state: health_state,
                tx: health_tx,
            },
            content: ContentHub {
                state: Arc::new(RwLock::new(crate::content::ContentSnapshot::default())),
                notifier: crate::content::ContentNotifier::noop(),
            },
            side_tasks: SideTasks::new(None, None, None),
            auto_reconnect: AutoReconnectSwitch::new(true),
            last_failure: Arc::new(RwLock::new(None)),
            timing: VTubeTiming::default(),
            supervision: Supervision::new(
                Arc::new(Notify::new()),
                publisher,
                creds,
                connected_notifier,
                bare_transport(),
            ),
        }
    }
}

impl Drop for VTubeClient {
    fn drop(&mut self) {
        self.side_tasks.abort_all();
        self.supervision.release();
    }
}

#[cfg(test)]
pub(crate) mod tests {

    use std::sync::atomic::{AtomicU32, Ordering as AO};
    use std::time::Duration;

    use async_trait::async_trait;
    use forge_storage::{CredentialId, CredentialsRepo, StorageError};

    use futures_util::SinkExt;

    use super::*;
    use crate::vts::socket::tests::DoomedWrite;
    use forge_events::{Event, EventPublisher};
    use forge_events::{PlatformConnectionChanged, TypedEvent};
    use forge_platform_core::{BuiltinControl, BuiltinStatus};

    pub(crate) use forge_events::test_support::CapturingPublisher;

    pub(crate) trait ConnectionEvents {
        fn connected_event(&self) -> Option<Event>;
        fn disconnected_event(&self) -> Option<Event>;
        fn disconnected_with_reason(&self, reason: &str) -> bool;
    }

    impl ConnectionEvents for CapturingPublisher {
        fn connected_event(&self) -> Option<Event> {
            self.events().into_iter().find(|e| {
                e.kind == "vtube.connection.changed"
                    && e.payload["is_connected"].as_bool() == Some(true)
            })
        }

        fn disconnected_event(&self) -> Option<Event> {
            self.events().into_iter().find(|e| {
                e.kind == "vtube.connection.changed"
                    && e.payload["is_connected"].as_bool() == Some(false)
            })
        }

        fn disconnected_with_reason(&self, reason: &str) -> bool {
            self.events().iter().any(|e| {
                e.kind == "vtube.connection.changed"
                    && e.payload["is_connected"].as_bool() == Some(false)
                    && e.payload["reason"].as_str() == Some(reason)
            })
        }
    }

    pub(crate) struct MockCreds {
        store: Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
        refused_reads: AtomicU32,
    }

    impl MockCreds {
        pub(crate) fn new() -> Arc<Self> {
            Arc::new(Self {
                store: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
                refused_reads: AtomicU32::new(0),
            })
        }

        pub(crate) fn refuse_next_read(&self) {
            self.refused_reads.fetch_add(1, AO::SeqCst);
        }

        pub(crate) fn creds(self: &Arc<Self>) -> Arc<dyn CredentialsRepo> {
            Arc::clone(self) as Arc<dyn CredentialsRepo>
        }

        pub(crate) fn has_key(&self, key: &str) -> bool {
            self.store.lock().unwrap().contains_key(key)
        }

        pub(crate) fn value(&self, key: &str) -> Option<String> {
            self.store.lock().unwrap().get(key).cloned()
        }

        pub(crate) fn insert(&self, key: &str, value: &str) {
            self.store
                .lock()
                .unwrap()
                .insert(key.to_owned(), value.to_owned());
        }
    }

    #[async_trait]
    impl CredentialsRepo for MockCreds {
        async fn store(&self, id: &CredentialId, plaintext: &str) -> Result<(), StorageError> {
            self.store
                .lock()
                .unwrap()
                .insert(id.as_str().to_owned(), plaintext.to_owned());
            Ok(())
        }

        async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
            let refused = self
                .refused_reads
                .try_update(AO::SeqCst, AO::SeqCst, |left| left.checked_sub(1))
                .is_ok();
            if refused {
                return Err(StorageError::Decryption);
            }
            Ok(self.store.lock().unwrap().get(id.as_str()).cloned())
        }

        async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
            Ok(self.store.lock().unwrap().remove(id.as_str()).is_some())
        }

        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            Ok(self
                .store
                .lock()
                .unwrap()
                .keys()
                .map(|k| CredentialId::new(k.clone()))
                .collect())
        }

        async fn last_refresh(
            &self,
            _id: &CredentialId,
        ) -> Result<Option<time::OffsetDateTime>, StorageError> {
            Ok(None)
        }

        async fn mark_refreshed(&self, _id: &CredentialId) -> Result<(), StorageError> {
            Ok(())
        }
    }

    pub(crate) async fn wait_for(cond: impl Fn() -> bool) -> bool {
        wait_until(SETTLE, cond).await
    }

    pub(crate) async fn wait_for_connected(publisher: &CapturingPublisher) -> bool {
        wait_for(|| publisher.connected_event().is_some()).await
    }

    pub(crate) const POLL_STEP: Duration = Duration::from_millis(10);

    pub(crate) const SETTLE: Duration = forge_test_support::HANG_GUARD;

    pub(crate) async fn wait_until(budget: Duration, cond: impl Fn() -> bool) -> bool {
        tokio::time::timeout(budget, async {
            while !cond() {
                tokio::time::sleep(POLL_STEP).await;
            }
        })
        .await
        .is_ok()
    }

    pub(crate) fn stored_token_creds() -> Arc<MockCreds> {
        let creds = MockCreds::new();
        creds.insert(
            "vtube:default",
            &serde_json::json!({ "token": "stored-token", "api_version": "1.0" }).to_string(),
        );
        creds
    }

    enum PeerCmd {
        Send(serde_json::Value),
        Close,
    }

    #[derive(Clone)]
    pub(crate) struct PeerTx(mpsc::UnboundedSender<PeerCmd>);

    impl PeerTx {
        fn frame(message_type: &str, request_id: &str, data: serde_json::Value) -> PeerCmd {
            PeerCmd::Send(serde_json::json!({
                "apiName": "VTubeStudioPublicAPI",
                "apiVersion": "1.0",
                "requestID": request_id,
                "messageType": message_type,
                "data": data,
            }))
        }

        pub(crate) fn reply(&self, request: &serde_json::Value, data: serde_json::Value) {
            let request_type = request["messageType"].as_str().unwrap_or("");
            let response_type = request_type.replace("Request", "Response");
            let request_id = request["requestID"].as_str().unwrap_or("");
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = self.0.send(Self::frame(&response_type, request_id, data));
        }

        pub(crate) fn api_error(&self, request: &serde_json::Value, error_id: i64, message: &str) {
            let request_id = request["requestID"].as_str().unwrap_or("");
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = self.0.send(Self::frame(
                "APIError",
                request_id,
                serde_json::json!({ "errorID": error_id, "message": message }),
            ));
        }

        pub(crate) fn event(&self, message_type: &str, data: serde_json::Value) {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = self.0.send(Self::frame(message_type, "", data));
        }

        pub(crate) fn close(&self) {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = self.0.send(PeerCmd::Close);
        }
    }

    pub(crate) struct PeerConn {
        frames: mpsc::UnboundedReceiver<serde_json::Value>,
        backlog: std::collections::VecDeque<serde_json::Value>,
        pub(crate) tx: PeerTx,
    }

    impl PeerConn {
        pub(crate) async fn expect(
            &mut self,
            message_type: &str,
            budget: Duration,
        ) -> serde_json::Value {
            if let Some(pos) = self
                .backlog
                .iter()
                .position(|f| f["messageType"] == message_type)
            {
                return self.backlog.remove(pos).unwrap();
            }
            let arrived = tokio::time::timeout(budget, async {
                loop {
                    match self.frames.recv().await {
                        Some(frame) if frame["messageType"] == message_type => return frame,
                        Some(frame) => self.backlog.push_back(frame),
                        None => panic!("the connection closed while waiting for {message_type}"),
                    }
                }
            })
            .await;
            match arrived {
                Ok(frame) => frame,
                Err(_) => panic!("no {message_type} from forge within {budget:?}"),
            }
        }

        pub(crate) async fn next_frame(&mut self) -> Option<serde_json::Value> {
            match self.backlog.pop_front() {
                Some(frame) => Some(frame),
                None => self.frames.recv().await,
            }
        }

        pub(crate) async fn socket_ended(&mut self) -> bool {
            tokio::time::timeout(SETTLE, async { while self.next_frame().await.is_some() {} })
                .await
                .is_ok()
        }

        pub(crate) async fn accept_cold_start(&mut self) {
            let token_request = self.expect("AuthenticationTokenRequest", SETTLE).await;
            self.tx.reply(
                &token_request,
                serde_json::json!({ "authenticationToken": "test-token-abc" }),
            );
            self.accept_login().await;
        }

        pub(crate) async fn accept_login(&mut self) {
            let login = self.expect("AuthenticationRequest", SETTLE).await;
            self.tx.reply(
                &login,
                serde_json::json!({ "authenticated": true, "reason": "" }),
            );
        }

        pub(crate) fn answer_all_except(
            mut self,
            is_silent: fn(&serde_json::Value) -> bool,
        ) -> (PeerTx, Arc<AtomicU32>) {
            let tx = self.tx.clone();
            let ignored = Arc::new(AtomicU32::new(0));
            let counter = Arc::clone(&ignored);
            let responder = self.tx.clone();
            tokio::spawn(async move {
                let mut pending: Vec<_> = self.backlog.drain(..).collect();
                loop {
                    for frame in pending.drain(..) {
                        if is_silent(&frame) {
                            counter.fetch_add(1, AO::SeqCst);
                        } else {
                            responder.reply(&frame, serde_json::json!({}));
                        }
                    }
                    match self.frames.recv().await {
                        Some(frame) => pending.push(frame),
                        None => return,
                    }
                }
            });
            (tx, ignored)
        }
    }

    pub(crate) struct FakeVts {
        pub(crate) endpoint: String,
        conns: mpsc::UnboundedReceiver<PeerConn>,
    }

    impl FakeVts {
        pub(crate) async fn bind() -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("ws://{}", listener.local_addr().unwrap());
            let (conns_tx, conns) = mpsc::unbounded_channel();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    if stream.set_nodelay(true).is_err() {
                        continue;
                    }
                    let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                        continue;
                    };
                    let (frames_tx, frames) = mpsc::unbounded_channel();
                    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
                    tokio::spawn(pump_peer_connection(ws, frames_tx, cmd_rx));
                    let conn = PeerConn {
                        frames,
                        backlog: std::collections::VecDeque::new(),
                        tx: PeerTx(cmd_tx),
                    };
                    if conns_tx.send(conn).is_err() {
                        return;
                    }
                }
            });
            Self { endpoint, conns }
        }

        pub(crate) fn connect(
            &self,
            publisher: &Arc<CapturingPublisher>,
            creds: &Arc<MockCreds>,
        ) -> VTubeClient {
            self.connect_with_timing(publisher, creds, VTubeTiming::default())
        }

        pub(crate) fn connect_with_timing(
            &self,
            publisher: &Arc<CapturingPublisher>,
            creds: &Arc<MockCreds>,
            timing: VTubeTiming,
        ) -> VTubeClient {
            VTubeClient::connect_with_timing(
                VTubeConfig {
                    endpoint: self.endpoint.clone(),
                },
                publisher.clone(),
                creds.creds(),
                timing,
            )
        }

        pub(crate) fn connect_with_doomed_write(
            &self,
            publisher: &Arc<CapturingPublisher>,
            creds: &Arc<MockCreds>,
            timing: VTubeTiming,
            doomed: DoomedWrite,
        ) -> VTubeClient {
            VTubeClient::start(
                VTubeConfig {
                    endpoint: self.endpoint.clone(),
                },
                publisher.clone(),
                creds.creds(),
                true,
                timing,
                doomed.on_the_first_dial(),
            )
        }

        pub(crate) async fn next_conn(&mut self, budget: Duration) -> Option<PeerConn> {
            tokio::time::timeout(budget, self.conns.recv())
                .await
                .ok()
                .flatten()
        }

        pub(crate) async fn next_redial(&mut self, budget: Duration) -> Option<PeerConn> {
            self.next_conn(budget).await
        }

        pub(crate) async fn logged_in_conn(&mut self) -> PeerConn {
            let Some(mut conn) = self.next_conn(SETTLE).await else {
                panic!("forge never dialed the fake VTube Studio");
            };
            conn.accept_login().await;
            conn
        }
    }

    async fn pump_peer_connection(
        mut ws: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
        frames: mpsc::UnboundedSender<serde_json::Value>,
        mut cmds: mpsc::UnboundedReceiver<PeerCmd>,
    ) {
        use tokio_tungstenite::tungstenite::Message;
        loop {
            tokio::select! {
                frame = futures_util::StreamExt::next(&mut ws) => match frame {
                    Some(Ok(Message::Text(text))) => {
                        #[expect(clippy::let_underscore_must_use, reason = "the receiver may already be gone")]
                        let _ = frames.send(serde_json::from_str(&text).unwrap_or_default());
                        if ws.send(Message::Pong(Vec::new().into())).await.is_err() {
                            return;
                        }
                    }
                    Some(Ok(_)) => {}
                    _ => return,
                },
                cmd = cmds.recv() => match cmd {
                    Some(PeerCmd::Send(value)) => {
                        if ws.send(Message::Text(value.to_string().into())).await.is_err() {
                            return;
                        }
                    }
                    Some(PeerCmd::Close) | None => {
                        #[expect(clippy::let_underscore_must_use, reason = "a failed close does not affect the scenario")]
                        let _ = ws.close(None).await;
                        while let Some(Ok(_)) = futures_util::StreamExt::next(&mut ws).await {}
                        return;
                    }
                },
            }
        }
    }

    #[tokio::test]
    async fn disconnect_emits_connection_changed_false() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let _client = vts.connect(&publisher, &MockCreds::new());
        let mut conn = vts.next_conn(SETTLE).await.unwrap();
        conn.accept_cold_start().await;

        conn.tx.close();

        assert!(
            wait_for(|| publisher.disconnected_event().is_some()).await,
            "expected vtube.connection.changed {{connected: false}}"
        );
    }

    #[tokio::test]
    async fn client_reconnects_after_server_close() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let _client = vts.connect(&publisher, &MockCreds::new());
        let mut conn = vts.next_conn(SETTLE).await.unwrap();
        conn.accept_cold_start().await;

        conn.tx.close();

        assert!(
            vts.next_redial(SETTLE).await.is_some(),
            "expected a reconnect"
        );
    }

    #[tokio::test]
    async fn cold_start_auth_stores_token_and_reaches_connected() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let creds = MockCreds::new();
        let _client = vts.connect(&publisher, &creds);
        let mut conn = vts.next_conn(SETTLE).await.unwrap();

        conn.accept_cold_start().await;

        assert!(
            wait_for_connected(&publisher).await,
            "expected connected after cold-start auth"
        );
        assert!(
            creds
                .value("vtube:default")
                .is_some_and(|blob| blob.contains("test-token-abc")),
            "the token from the documented reply must be persisted"
        );
    }

    #[tokio::test]
    async fn stored_token_logs_in_without_asking_for_a_new_one() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let creds = stored_token_creds();
        let _client = vts.connect(&publisher, &creds);
        let mut conn = vts.next_conn(SETTLE).await.unwrap();

        let login = conn.expect("AuthenticationRequest", SETTLE).await;
        assert_eq!(login["data"]["authenticationToken"], "stored-token");

        conn.tx.reply(
            &login,
            serde_json::json!({ "authenticated": true, "reason": "" }),
        );
        assert!(
            wait_for_connected(&publisher).await,
            "expected connected with stored token"
        );
    }

    fn first_disconnect_reason(publisher: &CapturingPublisher) -> Option<String> {
        publisher
            .events()
            .iter()
            .filter(|e| e.kind == "vtube.connection.changed")
            .filter_map(|e| e.payload["reason"].as_str())
            .find(|reason| *reason != "awaiting_approval")
            .map(str::to_owned)
    }

    #[tokio::test]
    async fn a_rejected_login_asks_for_auth_again_and_forgets_the_stored_token() {
        type Rejection = fn(&PeerTx, &serde_json::Value);
        let rejections: [(&str, Rejection); 2] = [
            ("authenticated false", |tx, login| {
                tx.reply(
                    login,
                    serde_json::json!({ "authenticated": false, "reason": "Plugin removed" }),
                );
            }),
            ("APIError 50", |tx, login| {
                tx.api_error(login, 50, "User has denied API access for this plugin");
            }),
        ];
        for (shape, reject) in rejections {
            let mut vts = FakeVts::bind().await;
            let publisher = CapturingPublisher::shared();
            let creds = stored_token_creds();
            let _client = vts.connect(&publisher, &creds);
            let mut conn = vts.next_conn(SETTLE).await.unwrap();

            let login = conn.expect("AuthenticationRequest", SETTLE).await;
            reject(&conn.tx, &login);

            assert!(
                wait_until(SETTLE, || {
                    publisher.disconnected_with_reason("auth_required")
                })
                .await,
                "{shape}: expected the auth_required reason"
            );
            assert!(
                !creds.has_key("vtube:default"),
                "{shape}: the rejected token must be cleared from the store"
            );
        }
    }

    #[tokio::test]
    async fn the_pairing_popup_reply_decides_between_denied_and_a_retryable_failure() {
        type PopupReply = fn(&PeerTx, &serde_json::Value);
        let cases: [(&str, PopupReply, &str); 3] = [
            (
                "user clicked Deny (APIError 50)",
                |tx, req| tx.api_error(req, 50, "User has denied API access for this plugin"),
                "auth_denied",
            ),
            (
                "any other APIError",
                |tx, req| tx.api_error(req, 1, "Internal server error"),
                "auth_failed",
            ),
            (
                "token response without a token",
                |tx, req| tx.reply(req, serde_json::json!({ "authenticationToken": "" })),
                "auth_failed",
            ),
        ];
        for (case, answer, expected) in cases {
            let mut vts = FakeVts::bind().await;
            let publisher = CapturingPublisher::shared();
            let _client = vts.connect(&publisher, &MockCreds::new());
            let mut conn = vts.next_conn(SETTLE).await.unwrap();

            let popup = conn.expect("AuthenticationTokenRequest", SETTLE).await;
            answer(&conn.tx, &popup);

            assert!(
                wait_until(SETTLE, || { first_disconnect_reason(&publisher).is_some() }).await,
                "{case}: no outcome was reported"
            );
            assert_eq!(
                first_disconnect_reason(&publisher).as_deref(),
                Some(expected),
                "{case}"
            );
        }
    }

    #[tokio::test]
    async fn connected_client_polls_expression_state() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let _client = vts.connect_with_timing(
            &publisher,
            &MockCreds::new(),
            VTubeTiming {
                expression_poll_interval: Duration::from_millis(1),
                ..VTubeTiming::default()
            },
        );
        let mut conn = vts.next_conn(SETTLE).await.unwrap();
        conn.accept_cold_start().await;

        conn.expect("ExpressionStateRequest", SETTLE).await;
    }

    #[tokio::test]
    async fn connect_failure_emits_connect_failed_reason_with_detail() {
        let publisher = CapturingPublisher::shared();
        let creds = MockCreds::new();
        let cfg = VTubeConfig {
            endpoint: "ws://127.0.0.1:0".to_owned(),
        };
        let _client = VTubeClient::connect(cfg, publisher.clone(), creds.creds());

        assert!(
            wait_for(|| publisher.disconnected_with_reason("connect_failed")).await,
            "a refused connection must emit the connect_failed reason token"
        );
        let ev = publisher
            .events()
            .iter()
            .find(|e| e.payload["reason"].as_str() == Some("connect_failed"))
            .cloned()
            .unwrap();
        assert!(
            ev.payload["detail"].as_str().is_some_and(|d| !d.is_empty()),
            "connect_failed must carry a non-empty human detail string"
        );
    }

    struct StateProbePublisher {
        client: Arc<OnceLock<Arc<VTubeClient>>>,
        tx: mpsc::UnboundedSender<(Event, Option<ConnectionState>)>,
    }

    impl EventPublisher for StateProbePublisher {
        fn publish(&self, event: Event) {
            let state = self.client.get().map(|c| c.connection_state());
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = self.tx.send((event, state));
        }
    }

    type ProbedEvents = mpsc::UnboundedReceiver<(Event, Option<ConnectionState>)>;

    async fn state_when(
        rx: &mut ProbedEvents,
        matches: impl Fn(&Event) -> bool,
    ) -> Option<Option<ConnectionState>> {
        tokio::time::timeout(SETTLE, async {
            loop {
                let (event, state) = rx.recv().await?;
                if matches(&event) {
                    return Some(state);
                }
            }
        })
        .await
        .ok()
        .flatten()
    }

    fn is_connected(event: &Event) -> bool {
        event.payload["is_connected"].as_bool() == Some(true)
    }

    fn has_reason(event: &Event, reason: &str) -> bool {
        event.payload["reason"].as_str() == Some(reason)
    }

    async fn serve_gated_token_rejection(
        listener: tokio::net::TcpListener,
        gate: tokio::sync::oneshot::Receiver<()>,
    ) {
        use tokio_tungstenite::tungstenite::Message;
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
            return;
        };
        let Ok(Some(Ok(Message::Text(text)))) =
            tokio::time::timeout(SETTLE, futures_util::StreamExt::next(&mut ws)).await
        else {
            return;
        };
        let req: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let request_id = req["requestID"].as_str().unwrap_or("unknown").to_owned();
        if gate.await.is_err() {
            return;
        }
        let resp = serde_json::json!({
            "apiName": "VTubeStudioPublicAPI",
            "apiVersion": "1.0",
            "requestID": request_id,
            "messageType": "AuthenticationResponse",
            "data": { "authenticated": false, "reason": "Plugin removed" }
        });
        ws.send(Message::Text(resp.to_string().into())).await.ok();
        while let Some(Ok(_)) = futures_util::StreamExt::next(&mut ws).await {}
    }

    #[tokio::test]
    async fn the_connection_state_is_already_settled_when_a_socket_close_is_published() {
        for (auto_reconnect, expected) in [
            (false, ConnectionState::Disconnected),
            (true, ConnectionState::Reconnecting),
        ] {
            let mut vts = FakeVts::bind().await;
            let (tx, mut rx) = mpsc::unbounded_channel();
            let slot: Arc<OnceLock<Arc<VTubeClient>>> = Arc::new(OnceLock::new());

            let client = Arc::new(VTubeClient::connect(
                VTubeConfig {
                    endpoint: vts.endpoint.clone(),
                },
                Arc::new(StateProbePublisher {
                    client: Arc::clone(&slot),
                    tx,
                }),
                MockCreds::new().creds(),
            ));
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the slot is filled at most once"
            )]
            let _ = slot.set(Arc::clone(&client));
            let mut conn = vts.next_conn(SETTLE).await.unwrap();
            conn.accept_cold_start().await;
            assert!(
                state_when(&mut rx, is_connected).await.is_some(),
                "expected the client to reach connected before the peer drops the socket"
            );
            client.set_auto_reconnect(auto_reconnect);
            conn.tx.close();

            let state = state_when(&mut rx, |e| has_reason(e, "socket_closed")).await;

            drop(client);
            assert_eq!(
                state,
                Some(Some(expected)),
                "state observed at the socket_closed publish with auto_reconnect = {auto_reconnect}"
            );
        }
    }

    const PARKED_WINDOW: Duration = Duration::from_millis(500);

    fn failure_code(client: &VTubeClient) -> Option<String> {
        client
            .connect_failure()
            .map(|failure| failure.code().name().to_owned())
    }

    fn is_disconnected(client: &VTubeClient) -> bool {
        client.connection_state() == ConnectionState::Disconnected
    }

    async fn parked_after_a_socket_close(
        vts: &mut FakeVts,
        publisher: &Arc<CapturingPublisher>,
    ) -> VTubeClient {
        let client = vts.connect(publisher, &stored_token_creds());
        let conn = vts.logged_in_conn().await;
        assert!(
            wait_until(SETTLE, || client.connection_state().is_connected()).await,
            "precondition: the session never reached connected"
        );
        client.set_auto_reconnect(false);
        conn.tx.close();
        assert!(
            wait_until(SETTLE, || is_disconnected(&client)).await,
            "precondition: the closed session never settled disconnected"
        );
        client
    }

    async fn parked_after_a_refused_connect(addr: std::net::SocketAddr) -> VTubeClient {
        let client = VTubeClient::connect(
            VTubeConfig {
                endpoint: format!("ws://{addr}"),
            },
            CapturingPublisher::shared(),
            MockCreds::new().creds(),
        );
        client.set_auto_reconnect(false);
        assert!(
            wait_until(SETTLE, || is_disconnected(&client)).await,
            "precondition: the refused connect never settled disconnected"
        );
        client
    }

    async fn closed_port() -> std::net::SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap()
    }

    async fn refusing_vts() -> (std::net::SocketAddr, mpsc::UnboundedReceiver<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (accept_tx, accept_rx) = mpsc::unbounded_channel();
        tokio::spawn(serve_refused_handshakes(listener, accept_tx));
        (addr, accept_rx)
    }

    #[tokio::test]
    async fn a_closed_socket_with_auto_reconnect_off_parks_until_auto_reconnect_is_turned_back_on()
    {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let client = parked_after_a_socket_close(&mut vts, &publisher).await;
        assert!(
            vts.next_redial(PARKED_WINDOW).await.is_none(),
            "precondition: a parked supervisor redialled on its own"
        );

        client.set_auto_reconnect(true);

        assert!(
            vts.next_conn(SETTLE).await.is_some(),
            "turning auto-reconnect back on never redialled VTube Studio"
        );
    }

    #[tokio::test]
    async fn a_parked_supervisor_ends_when_the_client_disconnects() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let client = parked_after_a_socket_close(&mut vts, &publisher).await;
        let handle = client.supervision.take_task().unwrap();
        assert!(
            !wait_until(PARKED_WINDOW, || handle.is_finished()).await,
            "precondition: the supervisor exited instead of parking"
        );

        client.disconnect().await.unwrap();

        assert!(
            tokio::time::timeout(SETTLE, handle).await.is_ok(),
            "a parked supervisor kept running after disconnect"
        );
    }

    #[tokio::test]
    async fn turning_auto_reconnect_off_while_retrying_settles_disconnected_without_waiting_out_the_pause()
     {
        let (addr, _accepted) = refusing_vts().await;
        let publisher = CapturingPublisher::shared();
        let client = VTubeClient::connect(
            VTubeConfig {
                endpoint: format!("ws://{addr}"),
            },
            publisher.clone(),
            MockCreds::new().creds(),
        );
        assert!(
            wait_until(SETTLE, || publisher
                .disconnected_with_reason("connect_failed"))
            .await,
            "precondition: the first attempt never failed"
        );

        client.set_auto_reconnect(false);

        assert!(
            wait_until(SETTLE, || is_disconnected(&client)).await,
            "turning auto-reconnect off waited for the backoff pause to end"
        );
    }

    #[tokio::test]
    async fn a_connect_to_a_closed_port_records_connect_refused() {
        let client = parked_after_a_refused_connect(closed_port().await).await;

        assert_eq!(failure_code(&client).as_deref(), Some("connect_refused"));
    }

    #[tokio::test]
    async fn a_socket_closed_by_vtube_studio_records_connection_lost() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let client = parked_after_a_socket_close(&mut vts, &publisher).await;

        assert_eq!(failure_code(&client).as_deref(), Some("connection_lost"));
    }

    #[tokio::test]
    async fn disconnecting_clears_the_recorded_connect_failure() {
        let client = parked_after_a_refused_connect(closed_port().await).await;
        assert!(
            failure_code(&client).is_some(),
            "precondition: a failure is recorded"
        );

        client.disconnect().await.unwrap();

        assert_eq!(failure_code(&client), None);
    }

    #[tokio::test]
    async fn a_successful_reconnect_clears_the_connection_lost_failure() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let client = parked_after_a_socket_close(&mut vts, &publisher).await;
        assert_eq!(
            failure_code(&client).as_deref(),
            Some("connection_lost"),
            "precondition: the lost session is recorded"
        );

        client.set_auto_reconnect(true);
        let _conn = vts.logged_in_conn().await;

        assert!(
            wait_until(SETTLE, || client.connection_state().is_connected()
                && failure_code(&client).is_none())
            .await,
            "the failure outlived the successful reconnect"
        );
    }

    #[tokio::test]
    async fn a_manual_reconnect_clears_the_previous_failure_while_the_new_attempt_is_pending() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hold = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let server = {
            let hold = Arc::clone(&hold);
            let accepted = Arc::clone(&accepted);
            tokio::spawn(async move {
                let mut held = Vec::new();
                while let Ok((stream, _)) = listener.accept().await {
                    accepted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if hold.load(std::sync::atomic::Ordering::SeqCst) {
                        held.push(stream);
                    }
                }
            })
        };
        let client = parked_after_a_refused_connect(addr).await;
        assert!(
            failure_code(&client).is_some(),
            "precondition: a failure is recorded"
        );
        hold.store(true, std::sync::atomic::Ordering::SeqCst);

        client.reconnect().await.unwrap();
        assert!(
            wait_until(SETTLE, || accepted
                .load(std::sync::atomic::Ordering::SeqCst)
                == 2)
            .await,
            "the second attempt never reached the server"
        );

        assert_eq!(failure_code(&client), None);
        server.abort();
    }

    #[tokio::test]
    async fn a_rejected_token_records_token_rejected_without_echoing_the_stored_token() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let client = vts.connect(&publisher, &stored_token_creds());
        let mut conn = vts.next_conn(SETTLE).await.unwrap();
        let login = conn.expect("AuthenticationRequest", SETTLE).await;
        conn.tx.reply(
            &login,
            serde_json::json!({ "authenticated": false, "reason": "Plugin removed" }),
        );
        assert!(
            wait_until(SETTLE, || is_disconnected(&client)).await,
            "precondition: the rejected token never settled disconnected"
        );

        let failure = client.connect_failure();

        let Some(failure) = failure else {
            panic!("a rejected token recorded no failure");
        };
        assert_eq!(failure.code().name(), "token_rejected");
        assert!(
            !format!("{failure:?}").contains("stored-token"),
            "the failure leaked the token"
        );
    }

    #[tokio::test]
    async fn a_rejected_token_stops_the_supervisor_even_with_auto_reconnect_on() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (gate_tx, gate_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(serve_gated_token_rejection(listener, gate_rx));
        let creds = MockCreds::new();
        creds.insert(
            "vtube:default",
            &serde_json::json!({ "token": "stale-token", "api_version": "1.0" }).to_string(),
        );
        let client = VTubeClient::connect(
            VTubeConfig {
                endpoint: format!("ws://{addr}"),
            },
            CapturingPublisher::shared(),
            creds.creds(),
        );

        client.set_auto_reconnect(true);
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = gate_tx.send(());

        let handle = client.supervision.take_task().unwrap();
        let stopped = tokio::time::timeout(SETTLE, handle).await;
        server.abort();
        assert!(
            stopped.is_ok(),
            "a rejected token must end the supervisor even while retries are enabled"
        );
    }

    #[tokio::test]
    async fn the_connection_state_is_already_disconnected_when_the_auth_rejection_is_published() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (gate_tx, gate_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(serve_gated_token_rejection(listener, gate_rx));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let slot: Arc<OnceLock<Arc<VTubeClient>>> = Arc::new(OnceLock::new());
        let creds = MockCreds::new();
        creds.insert(
            "vtube:default",
            &serde_json::json!({ "token": "stale-token", "api_version": "1.0" }).to_string(),
        );

        let client = Arc::new(VTubeClient::connect(
            VTubeConfig {
                endpoint: format!("ws://{addr}"),
            },
            Arc::new(StateProbePublisher {
                client: Arc::clone(&slot),
                tx,
            }),
            creds.creds(),
        ));
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the slot is filled at most once"
        )]
        let _ = slot.set(Arc::clone(&client));
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = gate_tx.send(());

        let state = state_when(&mut rx, |e| has_reason(e, "auth_required")).await;

        server.abort();
        drop(client);
        assert_eq!(state, Some(Some(ConnectionState::Disconnected)));
    }

    #[tokio::test]
    async fn the_client_announces_that_it_is_waiting_for_the_vts_approval_popup() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            while let Some(Ok(_)) = futures_util::StreamExt::next(&mut ws).await {}
        });
        let publisher = CapturingPublisher::shared();

        let _client = VTubeClient::connect(
            VTubeConfig {
                endpoint: format!("ws://{addr}"),
            },
            publisher.clone(),
            MockCreds::new().creds(),
        );

        assert!(
            wait_for(|| publisher.disconnected_with_reason("awaiting_approval")).await,
            "a cold start must announce the pending approval popup"
        );
    }

    const ATTEMPTS_BEFORE_VERDICT: usize = 3;

    async fn next_accept(accepted: &mut mpsc::UnboundedReceiver<()>, attempt: usize) {
        let next = tokio::time::timeout(SETTLE, accepted.recv()).await;
        assert!(
            matches!(next, Ok(Some(()))),
            "the supervisor stopped retrying before attempt {attempt}"
        );
    }

    async fn serve_refused_handshakes(
        listener: tokio::net::TcpListener,
        accepted: mpsc::UnboundedSender<()>,
    ) {
        while let Ok((stream, _)) = listener.accept().await {
            drop(stream);
            if accepted.send(()).is_err() {
                return;
            }
        }
    }

    fn announced_states(publisher: &CapturingPublisher) -> Vec<String> {
        publisher
            .events()
            .iter()
            .filter(|e| e.kind == PlatformConnectionChanged::KIND)
            .map(|e| {
                e.payload["state"]
                    .as_str()
                    .unwrap_or("<missing>")
                    .to_owned()
            })
            .collect()
    }

    #[tokio::test]
    async fn a_backoff_loop_announces_one_state_change_per_real_transition() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (accept_tx, mut accept_rx) = mpsc::unbounded_channel();
        let server = tokio::spawn(serve_refused_handshakes(listener, accept_tx));
        let publisher = CapturingPublisher::shared();

        let client = VTubeClient::connect(
            VTubeConfig {
                endpoint: format!("ws://{addr}"),
            },
            publisher.clone(),
            MockCreds::new().creds(),
        );

        for attempt in 1..=ATTEMPTS_BEFORE_VERDICT {
            next_accept(&mut accept_rx, attempt).await;
        }
        client.disconnect().await.unwrap();
        server.abort();

        assert_eq!(
            announced_states(&publisher),
            vec!["reconnecting".to_owned(), "disconnected".to_owned()],
            "{ATTEMPTS_BEFORE_VERDICT} refused attempts must announce one retry, then the shutdown"
        );
    }

    #[tokio::test]
    async fn a_session_reports_each_step_on_the_vtube_feed_as_well_as_the_shared_one() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let client = vts.connect(&publisher, &MockCreds::new());
        let mut conn = vts.next_conn(SETTLE).await.unwrap();
        conn.accept_cold_start().await;
        assert!(wait_for_connected(&publisher).await, "expected connected");
        assert_eq!(
            announced_states(&publisher),
            vec!["connected".to_owned()],
            "reaching a live session must also announce it on the shared feed"
        );

        conn.tx.close();
        assert!(
            wait_for(|| publisher.disconnected_with_reason("socket_closed")).await,
            "a dropped socket must still name socket_closed on the vtube feed"
        );

        let states = announced_states(&publisher);
        drop(client);
        assert_eq!(
            states,
            vec!["connected".to_owned(), "reconnecting".to_owned()],
            "the shared feed must follow the same session steps the vtube feed reports"
        );
    }

    #[tokio::test]
    async fn a_retired_client_stays_silent_when_its_server_speaks_afterwards() {
        let mut vts = FakeVts::bind().await;
        let publisher = CapturingPublisher::shared();
        let client = vts.connect(&publisher, &MockCreds::new());
        let mut conn = vts.next_conn(SETTLE).await.unwrap();
        conn.accept_cold_start().await;
        assert!(wait_for_connected(&publisher).await, "expected connected");
        client.disconnect().await.unwrap();
        drop(publisher.take());

        conn.tx.close();
        assert!(
            conn.socket_ended().await,
            "the retired client held on to its socket"
        );

        assert!(
            publisher.events().is_empty(),
            "a client whose disconnect already returned published again"
        );
    }

    fn announcements(publisher: &CapturingPublisher) -> Vec<(String, Option<bool>)> {
        publisher
            .events()
            .iter()
            .filter(|e| e.kind == PlatformConnectionChanged::KIND)
            .map(|e| {
                (
                    e.payload["state"]
                        .as_str()
                        .unwrap_or("<missing>")
                        .to_owned(),
                    e.payload["expected"].as_bool(),
                )
            })
            .collect()
    }

    #[derive(Debug, Clone, Copy)]
    enum LeaveConnected {
        UserDisconnects,
        UserReconnects,
        VtsClosesTheSocket,
    }

    #[tokio::test]
    async fn leaving_connected_is_flagged_expected_only_when_the_user_asked_for_it() {
        for (cause, want_state, want_expected) in [
            (LeaveConnected::UserDisconnects, "disconnected", true),
            (LeaveConnected::UserReconnects, "disconnected", true),
            (LeaveConnected::VtsClosesTheSocket, "reconnecting", false),
        ] {
            let mut vts = FakeVts::bind().await;
            let publisher = CapturingPublisher::shared();
            let client = vts.connect(&publisher, &MockCreds::new());
            let mut conn = vts.next_conn(SETTLE).await.unwrap();
            conn.accept_cold_start().await;
            assert!(
                wait_until(SETTLE, || {
                    announcements(&publisher)
                        .last()
                        .is_some_and(|(state, _)| state == "connected")
                })
                .await,
                "{cause:?}: never connected"
            );
            let before = announcements(&publisher).len();

            match cause {
                LeaveConnected::UserDisconnects => client.disconnect().await.unwrap(),
                LeaveConnected::UserReconnects => client.reconnect().await.unwrap(),
                LeaveConnected::VtsClosesTheSocket => conn.tx.close(),
            }
            assert!(
                wait_until(SETTLE, || { announcements(&publisher).len() > before }).await,
                "{cause:?}: never left connected"
            );

            assert_eq!(
                announcements(&publisher)[before],
                (want_state.to_owned(), Some(want_expected)),
                "{cause:?}"
            );
            client.disconnect().await.unwrap();
        }
    }
}
