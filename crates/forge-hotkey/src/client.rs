use forge_types::{IntegrationId, RecoverMutex, RecoverRwLock};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use forge_events::EventPublisher;
use forge_net::{TaskOwner, TaskShutdown};
use tokio::sync::{mpsc, oneshot};

use crate::backend::{BackendTier, HotkeyBackend, HotkeyId, NullBackend};
use crate::combo::HotkeyCombo;
use crate::config::HotkeyConfig;
use crate::error::HotkeyError;
use crate::health::HealthHub;
use crate::hold::{self, HoldLedger};
use crate::main_thread::MainThreadLink;
use crate::registrations::Registrations;
use crate::supervisor::{self, SupervisorCommand};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub struct EnableFailure {
    pub(crate) id: HotkeyId,
    pub(crate) combo: HotkeyCombo,
    pub(crate) error: HotkeyError,
}

pub struct HotkeyClient {
    pub(crate) id: IntegrationId,
    pub(crate) config: HotkeyConfig,
    pub(crate) backend: Arc<dyn HotkeyBackend>,
    registrations: RwLock<Registrations>,
    refused: Mutex<Vec<HotkeyCombo>>,
    id_counter: AtomicU32,
    pub(crate) publisher: Arc<dyn EventPublisher>,
    pub(crate) health: HealthHub,
    pub(crate) backend_tier: BackendTier,
    pub(crate) enabled: Arc<AtomicBool>,
    pub(crate) hold: HoldLedger,
    control_tx: mpsc::Sender<SupervisorCommand>,
    registration_serial: tokio::sync::Mutex<()>,
    tasks: TaskOwner,
}

impl HotkeyClient {
    pub(crate) fn start(
        config: HotkeyConfig,
        publisher: Arc<dyn EventPublisher>,
        backend: Arc<dyn HotkeyBackend>,
        backend_tier: BackendTier,
    ) -> Arc<Self> {
        let (control_tx, control_rx) = mpsc::channel::<SupervisorCommand>(8);
        let hold = HoldLedger::new(config.hold_ceiling_secs);

        let client = Arc::new(Self {
            id: crate::HOTKEY_INTEGRATION.id,
            config,
            backend,
            registrations: RwLock::new(Registrations::default()),
            refused: Mutex::new(Vec::new()),
            id_counter: AtomicU32::new(1),
            publisher,
            health: HealthHub::new(),
            backend_tier,
            enabled: Arc::new(AtomicBool::new(true)),
            hold,
            control_tx,
            registration_serial: tokio::sync::Mutex::new(()),
            tasks: TaskOwner::new(),
        });

        let fired_rx = client.backend.fired_rx();
        let restart_rx = client.backend.restart_rx();
        let session_rx = client.backend.session_events_rx();
        let c = Arc::clone(&client);
        client.tasks.spawn_until_stopped(async move {
            supervisor::run_supervisor(c, fired_rx, restart_rx, session_rx, control_rx).await;
        });

        client
    }

    pub async fn new(
        config: HotkeyConfig,
        publisher: Arc<dyn EventPublisher>,
        main_thread: MainThreadLink,
    ) -> Arc<Self> {
        select_and_start(config, publisher, main_thread).await
    }

    pub async fn shutdown(&self, grace: Duration) -> TaskShutdown {
        let (supervisor, backend) =
            tokio::join!(self.tasks.shutdown(grace), self.backend.shutdown(grace));
        match (supervisor, backend) {
            (TaskShutdown::Drained, TaskShutdown::Drained) => TaskShutdown::Drained,
            (TaskShutdown::Aborted { tasks }, TaskShutdown::Drained)
            | (TaskShutdown::Drained, TaskShutdown::Aborted { tasks }) => {
                TaskShutdown::Aborted { tasks }
            }
            (TaskShutdown::Aborted { tasks: left }, TaskShutdown::Aborted { tasks: right }) => {
                TaskShutdown::Aborted {
                    tasks: left + right,
                }
            }
        }
    }

    pub async fn register(&self, combo: HotkeyCombo) -> Result<HotkeyId, HotkeyError> {
        let _serial = self.registration_serial.lock().await;
        let combo_str = combo.as_str().to_owned();

        if self.registrations.read_recover().contains_combo(&combo_str) {
            self.note_conflict();
            return Err(HotkeyError::AlreadyRegistered { combo: combo_str });
        }

        let id = HotkeyId(self.id_counter.fetch_add(1, Ordering::Relaxed));

        if self.os_registration_active() {
            self.backend.register(id, &combo).await.map_err(|e| {
                if matches!(e, HotkeyError::AlreadyRegistered { .. }) {
                    self.note_conflict();
                }
                e
            })?;
        }

        self.registrations.write_recover().insert(id, combo);

        supervisor::emit_registered(self, &combo_str, id.0);

        Ok(id)
    }

    pub async fn unregister(&self, id: HotkeyId) -> Result<(), HotkeyError> {
        let _serial = self.registration_serial.lock().await;
        let combo = self.registrations.read_recover().combo_of(id).cloned();

        let Some(combo) = combo else {
            return Ok(());
        };

        let combo_str = combo.as_str().to_owned();

        let still_held = self.hold.unreleased.lock_recover().contains(&id);
        if self.os_registration_active() || still_held {
            self.backend.unregister(id).await?;
        }

        hold::close_synthesized(self, id);

        self.registrations.write_recover().remove(id);

        supervisor::emit_unregistered(self, &combo_str, id.0);

        Ok(())
    }

    pub(crate) fn forget_registration(&self, id: HotkeyId) {
        let combo = self.registrations.write_recover().remove(id);
        let Some(combo) = combo else {
            return;
        };
        hold::close_synthesized(self, id);
        supervisor::emit_unregistered(self, combo.as_str(), id.0);
    }

    pub async fn disable(&self) -> Result<(), HotkeyError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_command(SupervisorCommand::Disable(reply_tx))
            .await?;
        tokio::time::timeout(COMMAND_TIMEOUT, reply_rx)
            .await
            .map_err(|_| HotkeyError::SupervisorUnavailable)?
            .map_err(|_| HotkeyError::SupervisorUnavailable)?
    }

    pub async fn enable(&self) -> Result<Vec<EnableFailure>, HotkeyError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_command(SupervisorCommand::Enable(reply_tx))
            .await?;
        let registrations = self.registered_count() + self.refused.lock_recover().len();
        let budget = COMMAND_TIMEOUT.saturating_mul(
            u32::try_from(registrations)
                .unwrap_or(u32::MAX)
                .saturating_add(1),
        );
        tokio::time::timeout(budget, reply_rx)
            .await
            .map_err(|_| HotkeyError::SupervisorUnavailable)?
            .map_err(|_| HotkeyError::SupervisorUnavailable)
    }

    pub(crate) fn note_refused(&self, combos: impl IntoIterator<Item = HotkeyCombo>) {
        self.refused.lock_recover().extend(combos);
    }

    pub(crate) fn take_refused(&self) -> Vec<HotkeyCombo> {
        std::mem::take(&mut *self.refused.lock_recover())
    }

    pub(crate) fn drop_unwanted_refused(&self, wanted: &BTreeSet<String>) {
        self.refused
            .lock_recover()
            .retain(|combo| wanted.contains(combo.as_str()));
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub(crate) fn hold_ceiling(&self) -> Option<Duration> {
        match self.hold.ceiling_secs.load(Ordering::Relaxed) {
            0 => None,
            secs => Some(Duration::from_secs(secs)),
        }
    }

    pub fn set_hold_ceiling(&self, secs: Option<u64>) {
        self.hold
            .ceiling_secs
            .store(secs.unwrap_or(0), Ordering::Relaxed);
    }

    pub fn release_open_holds(&self) {
        hold::close_all_synthesized(self);
    }

    fn os_registration_active(&self) -> bool {
        self.enabled.load(Ordering::Relaxed) || self.backend.delivery_gate_only()
    }

    async fn send_command(&self, cmd: SupervisorCommand) -> Result<(), HotkeyError> {
        tokio::time::timeout(COMMAND_TIMEOUT, self.control_tx.send(cmd))
            .await
            .map_err(|_| HotkeyError::SupervisorUnavailable)?
            .map_err(|_| HotkeyError::SupervisorUnavailable)
    }

    pub fn registered_combos(&self) -> Vec<(HotkeyId, HotkeyCombo)> {
        self.registrations.read_recover().entries()
    }

    pub(crate) fn registered_count(&self) -> usize {
        self.registrations.read_recover().len()
    }

    pub(crate) fn has_registered_combo(&self, combo: &str) -> bool {
        self.registrations.read_recover().contains_combo(combo)
    }

    fn note_conflict(&self) {
        let mut snap = self.health.state.lock_recover();
        snap.conflict_count = snap.conflict_count.saturating_add(1);
    }

    pub fn last_synthesized_release(&self) -> Option<time::OffsetDateTime> {
        self.health.state.lock_recover().last_synthesized_release_at
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(backend_tier: BackendTier) -> Arc<Self> {
        use crate::backend::tests::MockPortalBackend;
        use forge_events::test_support::NullPublisher;

        let (backend, _tx) = MockPortalBackend::new();
        let (control_tx, _control_rx) = mpsc::channel::<SupervisorCommand>(8);

        Arc::new(Self {
            id: crate::HOTKEY_INTEGRATION.id,
            config: HotkeyConfig::default(),
            backend: Arc::new(backend),
            registrations: RwLock::new(Registrations::default()),
            refused: Mutex::new(Vec::new()),
            id_counter: AtomicU32::new(1),
            publisher: Arc::new(NullPublisher),
            health: HealthHub::new(),
            backend_tier,
            enabled: Arc::new(AtomicBool::new(true)),
            hold: HoldLedger::new(HotkeyConfig::default().hold_ceiling_secs),
            control_tx,
            registration_serial: tokio::sync::Mutex::new(()),
            tasks: TaskOwner::new(),
        })
    }
}

async fn select_and_start(
    config: HotkeyConfig,
    publisher: Arc<dyn EventPublisher>,
    main_thread: MainThreadLink,
) -> Arc<HotkeyClient> {
    #[cfg(feature = "test-support")]
    if main_thread.is_offline() {
        return HotkeyClient::start(
            config,
            publisher,
            Arc::new(NullBackend::new()),
            BackendTier::Unavailable,
        );
    }

    #[cfg(target_os = "linux")]
    {
        drop(main_thread);
        use crate::backend::evdev::EvdevBackend;
        use crate::backend::portal::{PortalBackend, session_portal};

        let portal = match session_portal(&config.app_name).await {
            Ok(portal) => PortalBackend::new(portal).await,
            Err(e) => Err(e),
        };
        let portal_reason = match portal {
            Ok(portal) => {
                return HotkeyClient::start(
                    config,
                    publisher,
                    Arc::new(portal),
                    BackendTier::Native,
                );
            }
            Err(e) => e.to_string(),
        };

        match EvdevBackend::try_new().await {
            Ok(evdev) => {
                tracing::info!(portal = %portal_reason, "global shortcuts: using evdev backend");
                HotkeyClient::start(config, publisher, Arc::new(evdev), BackendTier::Fallback)
            }
            Err(e) => {
                tracing::warn!(
                    portal = %portal_reason,
                    evdev = %e,
                    "global shortcuts unavailable: hotkeys will not fire; install forge so the desktop portal grants an app id, or add your user to the 'input' group for evdev access"
                );
                let detail = format!("portal: {portal_reason}; evdev: {e}");
                let client = {
                    let backend = Arc::new(NullBackend::new());
                    HotkeyClient::start(
                        config,
                        Arc::clone(&publisher),
                        backend,
                        BackendTier::Unavailable,
                    )
                };
                supervisor::emit_portal_unavailable(&client, &detail);
                client
            }
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        use crate::backend::global::GlobalHotkeyBackend;

        match GlobalHotkeyBackend::new(main_thread).await {
            Ok(backend) => {
                HotkeyClient::start(config, publisher, Arc::new(backend), BackendTier::Native)
            }
            Err(e) => {
                tracing::error!(error = %e, "GlobalHotkeyBackend unavailable");
                let client = HotkeyClient::start(
                    config,
                    Arc::clone(&publisher),
                    Arc::new(NullBackend::new()),
                    BackendTier::Unavailable,
                );
                supervisor::emit_portal_unavailable(&client, &e.to_string());
                client
            }
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        drop(main_thread);
        let backend = Arc::new(NullBackend::new());
        HotkeyClient::start(config, publisher, backend, BackendTier::Unavailable)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use forge_events::EventPublisher;
    #[cfg(target_os = "linux")]
    use forge_platform_core::HealthText;

    use super::*;

    use crate::backend::tests::{MockFailAllBackend, MockPortalBackend};
    use crate::vocabulary::event_kinds;
    pub(crate) use forge_events::test_support::CapturingPublisher;

    #[cfg(target_os = "linux")]
    const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(120);

    pub(crate) fn noop_publisher() -> Arc<dyn EventPublisher> {
        Arc::new(forge_events::test_support::NullPublisher)
    }

    pub(crate) fn start_supervised(
        backend: MockPortalBackend,
        publisher: Arc<dyn EventPublisher>,
    ) -> Arc<HotkeyClient> {
        HotkeyClient::start(
            HotkeyConfig::default(),
            publisher,
            Arc::new(backend),
            BackendTier::Native,
        )
    }

    async fn drain_fired(tx: &mpsc::Sender<crate::backend::HotkeyFiredEvent>) {
        while tx.capacity() < tx.max_capacity() {
            tokio::task::yield_now().await;
        }
    }

    async fn wait_for_kind(publisher: &CapturingPublisher, kind: &str) {
        publisher.wait_for_kind(kind).await;
    }

    fn combo(s: &str) -> HotkeyCombo {
        HotkeyCombo::parse(s).unwrap()
    }

    async fn send_edge(
        tx: &mpsc::Sender<crate::backend::HotkeyFiredEvent>,
        id: HotkeyId,
        c: &HotkeyCombo,
        edge: crate::bindings::row::HotkeyEdge,
    ) {
        tx.send(crate::backend::HotkeyFiredEvent {
            id,
            combo: c.clone(),
            timestamp_us: 0,
            edge,
        })
        .await
        .unwrap();
        drain_fired(tx).await;
    }

    async fn press(
        tx: &mpsc::Sender<crate::backend::HotkeyFiredEvent>,
        id: HotkeyId,
        c: &HotkeyCombo,
    ) {
        send_edge(tx, id, c, crate::bindings::row::HotkeyEdge::Press).await;
    }

    async fn release(
        tx: &mpsc::Sender<crate::backend::HotkeyFiredEvent>,
        id: HotkeyId,
        c: &HotkeyCombo,
    ) {
        send_edge(tx, id, c, crate::bindings::row::HotkeyEdge::Release).await;
    }

    fn released_event(publisher: &CapturingPublisher) -> forge_events::Event {
        publisher.find_kind(event_kinds::GLOBAL_RELEASED).unwrap()
    }

    struct SuspendingBackend;

    #[async_trait::async_trait]
    impl HotkeyBackend for SuspendingBackend {
        async fn register(&self, _id: HotkeyId, _combo: &HotkeyCombo) -> Result<(), HotkeyError> {
            tokio::task::yield_now().await;
            Ok(())
        }

        async fn unregister(&self, _id: HotkeyId) -> Result<(), HotkeyError> {
            tokio::task::yield_now().await;
            Ok(())
        }

        fn fired_rx(&self) -> Option<mpsc::Receiver<crate::backend::HotkeyFiredEvent>> {
            None
        }
    }

    #[cfg(target_os = "linux")]
    fn backend_tile(client: &HotkeyClient) -> Option<(bool, Option<HealthText>)> {
        use forge_platform_core::{BuiltinHealth, HealthValue};
        match client
            .metrics()
            .into_iter()
            .find(|metric| metric.id == crate::health::BACKEND_METRIC)?
            .value
        {
            HealthValue::Status { active, detail, .. } => Some((active, detail)),
            _ => None,
        }
    }

    #[cfg(target_os = "linux")]
    async fn next_backend_delta(stream: &mut forge_platform_core::HealthStream) {
        use tokio_stream::StreamExt;

        let delta = async {
            while let Some(delta) = stream.next().await {
                if delta.metric == crate::health::BACKEND_METRIC {
                    return;
                }
            }
            panic!("the health stream ended before a backend delta");
        };
        tokio::time::timeout(HANG_GUARD, delta)
            .await
            .expect("no backend delta was pushed");
    }

    mod register {
        use super::*;

        #[tokio::test]
        async fn stores_combo_under_returned_id() {
            let client = HotkeyClient::new_for_test(BackendTier::Native);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            let combos = client.registered_combos();
            assert!(combos.iter().any(|(i, stored)| i == &id && stored == &c));
        }

        #[tokio::test]
        async fn fails_already_registered_when_combo_is_held() {
            let client = HotkeyClient::new_for_test(BackendTier::Native);
            let c = combo("Ctrl+A");
            client.register(c.clone()).await.unwrap();
            let err = client.register(c).await.unwrap_err();
            assert!(matches!(err, HotkeyError::AlreadyRegistered { .. }));
        }

        #[tokio::test]
        async fn publishes_registered_event() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            client.register(combo("Ctrl+B")).await.unwrap();
            assert!(publisher.has_kind(event_kinds::REGISTERED));
        }

        #[tokio::test]
        async fn fails_already_registered_on_backend_conflict() {
            let (backend, _tx) = MockPortalBackend::new();
            backend.add_conflict("Alt+X");
            let client = start_supervised(backend, noop_publisher());
            let err = client.register(combo("Alt+X")).await.unwrap_err();
            assert!(matches!(err, HotkeyError::AlreadyRegistered { .. }));
        }

        #[tokio::test]
        async fn fails_permission_denied_when_backend_denies() {
            let client = HotkeyClient::start(
                HotkeyConfig::default(),
                noop_publisher(),
                Arc::new(MockFailAllBackend::new()),
                BackendTier::Unavailable,
            );
            let err = client.register(combo("Ctrl+D")).await.unwrap_err();
            assert!(matches!(err, HotkeyError::PermissionDenied));
        }

        #[tokio::test]
        async fn parallel_same_combo_leaves_one_success() {
            let client = HotkeyClient::start(
                HotkeyConfig::default(),
                noop_publisher(),
                Arc::new(SuspendingBackend),
                BackendTier::Unavailable,
            );
            let c = combo("Ctrl+F1");

            let (first, second) =
                tokio::join!(client.register(c.clone()), client.register(c.clone()));

            let refused = [&first, &second].into_iter().find(|r| r.is_err());
            assert!(
                matches!(refused, Some(Err(HotkeyError::AlreadyRegistered { .. }))),
                "{first:?} / {second:?}"
            );
            assert_eq!(client.registered_combos().len(), 1);
        }
    }

    mod unregister {
        use super::*;

        #[tokio::test]
        async fn removes_combo() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let id = client.register(combo("Ctrl+C")).await.unwrap();

            client.unregister(id).await.unwrap();

            assert!(client.registered_combos().is_empty());
        }

        #[tokio::test]
        async fn publishes_unregistered_event() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let id = client.register(combo("Ctrl+C")).await.unwrap();

            client.unregister(id).await.unwrap();

            assert!(publisher.has_kind(event_kinds::UNREGISTERED));
        }

        #[tokio::test]
        async fn keeps_combo_when_os_refuses() {
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let client = start_supervised(backend, noop_publisher());
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);

            client.unregister(id).await.unwrap_err();

            assert_eq!(client.registered_combos(), vec![(id, c)]);
        }

        #[tokio::test]
        async fn retry_releases_held_grab() {
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let unregister_calls = Arc::clone(&backend.unregister_calls);
            let client = start_supervised(backend, noop_publisher());
            let id = client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);
            client.unregister(id).await.unwrap_err();
            fail_unregister.store(false, Ordering::Relaxed);

            client.unregister(id).await.unwrap();

            assert_eq!(
                (
                    unregister_calls.load(Ordering::Relaxed),
                    client.registered_combos().is_empty()
                ),
                (2, true)
            );
        }
    }

    mod null_backend {
        use super::*;

        #[tokio::test]
        async fn register_fails_backend_unavailable() {
            let client = HotkeyClient::start(
                HotkeyConfig::default(),
                noop_publisher(),
                Arc::new(NullBackend::new()),
                BackendTier::Unavailable,
            );

            let err = client.register(combo("Ctrl+D")).await.unwrap_err();

            assert!(matches!(err, HotkeyError::BackendUnavailable), "{err:?}");
        }

        #[tokio::test]
        async fn disable_switches_engine_off() {
            let client = HotkeyClient::start(
                HotkeyConfig::default(),
                noop_publisher(),
                Arc::new(NullBackend::new()),
                BackendTier::Unavailable,
            );

            client.disable().await.unwrap();

            assert!(!client.is_enabled());
        }

        #[tokio::test]
        async fn enable_switches_engine_on() {
            let client = HotkeyClient::start(
                HotkeyConfig::default(),
                noop_publisher(),
                Arc::new(NullBackend::new()),
                BackendTier::Unavailable,
            );
            client.disable().await.unwrap();

            client.enable().await.unwrap();

            assert!(client.is_enabled());
        }
    }

    #[cfg(target_os = "linux")]
    mod portal_unavailable {
        use super::*;

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn carries_reason_with_detail() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);

            crate::supervisor::emit_portal_unavailable(
                &client,
                "portal: no session; evdev: denied",
            );

            let ev = publisher
                .find_kind(event_kinds::PORTAL_UNAVAILABLE)
                .unwrap();
            assert_eq!(ev.payload["reason"], "no_hotkey_backend_available");
            assert_eq!(ev.payload["detail"], "portal: no session; evdev: denied");
        }
    }

    mod disable {
        use super::*;

        #[tokio::test]
        async fn drops_os_grabs_keeping_registry() {
            let (backend, _tx) = MockPortalBackend::new();
            let os_registered = Arc::clone(&backend.registered);
            let client = start_supervised(backend, noop_publisher());
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();

            client.disable().await.unwrap();

            assert!(os_registered.lock().unwrap().is_empty());
            assert_eq!(client.registered_combos(), vec![(id, c)]);
        }

        #[tokio::test]
        async fn switches_engine_off_before_returning() {
            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Ctrl+F1")).await.unwrap();

            client.disable().await.unwrap();

            assert!(!client.is_enabled());
        }

        #[tokio::test]
        async fn redundant_call_keeps_next_enable_working() {
            let (backend, _tx) = MockPortalBackend::new();
            let os_registered = Arc::clone(&backend.registered);
            let client = start_supervised(backend, noop_publisher());
            let id = client.register(combo("Ctrl+F1")).await.unwrap();

            client.disable().await.unwrap();
            client.disable().await.unwrap();
            let failures = client.enable().await.unwrap();

            assert!(failures.is_empty());
            assert!(client.is_enabled());
            assert!(os_registered.lock().unwrap().contains_key(&id.0));
        }

        #[tokio::test]
        async fn delivers_events_queued_before_it() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);

            let mut registered = Vec::new();
            for name in ["Ctrl+F1", "Ctrl+F2", "Ctrl+F3", "Ctrl+F4", "Ctrl+F5"] {
                let c = combo(name);
                let id = client.register(c.clone()).await.unwrap();
                registered.push((id, c));
            }

            for (id, c) in &registered {
                inject_tx
                    .send(crate::backend::HotkeyFiredEvent {
                        id: *id,
                        combo: c.clone(),
                        timestamp_us: 0,
                        edge: crate::bindings::row::HotkeyEdge::Press,
                    })
                    .await
                    .unwrap();
            }
            client.disable().await.unwrap();

            assert_eq!(publisher.count_kind(event_kinds::GLOBAL_PRESSED), 5);
        }
    }

    mod enable {
        use super::*;

        #[tokio::test]
        async fn restores_os_grabs_under_same_ids() {
            let (backend, _tx) = MockPortalBackend::new();
            let os_registered = Arc::clone(&backend.registered);
            let client = start_supervised(backend, noop_publisher());
            let first = client.register(combo("Ctrl+F1")).await.unwrap();
            let second = client.register(combo("Alt+F2")).await.unwrap();

            client.disable().await.unwrap();
            let failures = client.enable().await.unwrap();

            assert!(failures.is_empty());
            let os = os_registered.lock().unwrap();
            assert_eq!(os.get(&first.0).map(String::as_str), Some("Ctrl+F1"));
            assert_eq!(os.get(&second.0).map(String::as_str), Some("Alt+F2"));
        }

        #[tokio::test]
        async fn grabs_combo_registered_while_disabled() {
            let (backend, _tx) = MockPortalBackend::new();
            let os_registered = Arc::clone(&backend.registered);
            let client = start_supervised(backend, noop_publisher());

            client.disable().await.unwrap();
            let id = client.register(combo("Ctrl+F3")).await.unwrap();
            assert!(os_registered.lock().unwrap().is_empty());

            client.enable().await.unwrap();

            assert_eq!(
                os_registered.lock().unwrap().get(&id.0).map(String::as_str),
                Some("Ctrl+F3")
            );
        }

        #[tokio::test]
        async fn reports_refused_combo() {
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client = start_supervised(backend, noop_publisher());
            let taken = client.register(combo("Alt+X")).await.unwrap();
            client.register(combo("Ctrl+F1")).await.unwrap();

            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());
            let failures = client.enable().await.unwrap();

            assert_eq!(failures.len(), 1);
            assert_eq!(failures[0].id, taken);
            assert_eq!(failures[0].combo, combo("Alt+X"));
            assert!(matches!(
                failures[0].error,
                HotkeyError::AlreadyRegistered { .. }
            ));
        }

        #[tokio::test]
        async fn registers_others_when_one_is_refused() {
            let (backend, _tx) = MockPortalBackend::new();
            let os_registered = Arc::clone(&backend.registered);
            let refuse = Arc::clone(&backend.fail_on);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Alt+X")).await.unwrap();
            let free = client.register(combo("Ctrl+F1")).await.unwrap();
            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());

            client.enable().await.unwrap();

            assert!(os_registered.lock().unwrap().contains_key(&free.0));
        }

        #[tokio::test]
        async fn touches_no_backend_when_already_enabled() {
            let (backend, _tx) = MockPortalBackend::new();
            let registers = Arc::clone(&backend.register_calls);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Ctrl+F1")).await.unwrap();

            let failures = client.enable().await.unwrap();

            assert!(failures.is_empty());
            assert_eq!(registers.load(Ordering::Relaxed), 1);
        }
    }

    mod refused_on_enable {
        use super::*;

        #[tokio::test]
        async fn leaves_registry() {
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Alt+X")).await.unwrap();
            let free = client.register(combo("Ctrl+F1")).await.unwrap();

            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());
            client.enable().await.unwrap();

            assert_eq!(client.registered_combos(), vec![(free, combo("Ctrl+F1"))]);
        }

        #[tokio::test]
        async fn publishes_unregistered_event() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            client.register(combo("Alt+X")).await.unwrap();
            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());

            client.enable().await.unwrap();

            assert!(publisher.has_kind(event_kinds::UNREGISTERED));
        }

        #[tokio::test]
        async fn can_be_claimed_again() {
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Alt+X")).await.unwrap();
            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());
            client.enable().await.unwrap();
            refuse.lock().unwrap().clear();

            let claimed = client.register(combo("Alt+X")).await;

            assert!(claimed.is_ok(), "{claimed:?}");
        }

        #[tokio::test]
        async fn is_grabbed_by_next_enable() {
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Alt+X")).await.unwrap();
            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());
            client.enable().await.unwrap();
            refuse.lock().unwrap().clear();

            let failures = client.enable().await.unwrap();

            assert!(failures.is_empty());
            assert_eq!(
                client
                    .registered_combos()
                    .into_iter()
                    .map(|(_, registered)| registered)
                    .collect::<Vec<_>>(),
                [combo("Alt+X")]
            );
        }

        #[tokio::test]
        async fn stays_owed_through_disable_cycle() {
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Alt+X")).await.unwrap();
            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());
            client.enable().await.unwrap();

            client.enable().await.unwrap();
            assert!(client.registered_combos().is_empty());
            client.disable().await.unwrap();
            refuse.lock().unwrap().clear();
            client.enable().await.unwrap();

            assert_eq!(client.registered_combos().len(), 1);
        }
    }

    mod delivery_gate_backend {
        use super::*;

        #[tokio::test]
        async fn keeps_grabs_across_disable_cycle() {
            let (backend, _tx) = MockPortalBackend::new_delivery_gate_only();
            let os_registered = Arc::clone(&backend.registered);
            let registers = Arc::clone(&backend.register_calls);
            let unregisters = Arc::clone(&backend.unregister_calls);
            let client = start_supervised(backend, noop_publisher());
            let id = client.register(combo("Ctrl+F1")).await.unwrap();

            client.disable().await.unwrap();
            client.enable().await.unwrap();

            assert_eq!(registers.load(Ordering::Relaxed), 1);
            assert_eq!(unregisters.load(Ordering::Relaxed), 0);
            assert!(os_registered.lock().unwrap().contains_key(&id.0));
        }
    }

    mod engine_switch {
        use super::*;

        #[tokio::test]
        async fn disable_publishes_disabled_event() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);

            client.disable().await.unwrap();

            assert_eq!(
                (
                    publisher.has_kind(event_kinds::ENGINE_DISABLED),
                    publisher.has_kind(event_kinds::ENGINE_ENABLED)
                ),
                (true, false)
            );
        }

        #[tokio::test]
        async fn enable_publishes_enabled_event() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            client.disable().await.unwrap();

            client.enable().await.unwrap();

            assert!(publisher.has_kind(event_kinds::ENGINE_ENABLED));
        }

        #[tokio::test]
        async fn publishes_once_per_real_transition() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);

            client.disable().await.unwrap();
            client.disable().await.unwrap();
            client.enable().await.unwrap();
            client.enable().await.unwrap();

            assert_eq!(publisher.count_kind(event_kinds::ENGINE_DISABLED), 1);
            assert_eq!(publisher.count_kind(event_kinds::ENGINE_ENABLED), 1);
        }
    }

    mod refused_disable {
        use super::*;

        #[tokio::test]
        async fn returns_error() {
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);

            let refused = client.disable().await;

            assert!(
                matches!(refused, Err(HotkeyError::MainThreadUnavailable)),
                "{refused:?}"
            );
        }

        async fn refuse_disable(
            publisher: Arc<dyn EventPublisher>,
        ) -> (
            Arc<HotkeyClient>,
            mpsc::Sender<crate::backend::HotkeyFiredEvent>,
        ) {
            let (backend, fired) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let client = start_supervised(backend, publisher);
            client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);
            client.disable().await.unwrap_err();
            (client, fired)
        }

        #[tokio::test]
        async fn stops_delivery() {
            let (client, _fired) = refuse_disable(noop_publisher()).await;

            assert!(!client.is_enabled());
        }

        #[tokio::test]
        async fn publishes_nothing() {
            let publisher = CapturingPublisher::shared();

            let _engine = refuse_disable(Arc::clone(&publisher) as Arc<dyn EventPublisher>).await;

            assert_eq!(publisher.count_kind(event_kinds::ENGINE_DISABLED), 0);
        }

        #[tokio::test]
        async fn retry_releases_grab_announcing_once() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let os_registered = Arc::clone(&backend.registered);
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);
            client.disable().await.unwrap_err();
            fail_unregister.store(false, Ordering::Relaxed);

            client.disable().await.unwrap();

            assert!(os_registered.lock().unwrap().is_empty());
            assert_eq!(publisher.count_kind(event_kinds::ENGINE_DISABLED), 1);
        }

        #[tokio::test]
        async fn keeps_grab_while_retries_fail() {
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let unregister_calls = Arc::clone(&backend.unregister_calls);
            let os_registered = Arc::clone(&backend.registered);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);
            client.disable().await.unwrap_err();
            client.disable().await.unwrap_err();
            fail_unregister.store(false, Ordering::Relaxed);

            client.disable().await.unwrap();

            assert_eq!(unregister_calls.load(Ordering::Relaxed), 3);
            assert!(os_registered.lock().unwrap().is_empty());
        }

        #[tokio::test]
        async fn enable_reuses_held_grab() {
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let register_calls = Arc::clone(&backend.register_calls);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);
            client.disable().await.unwrap_err();

            let failures = client.enable().await.unwrap();

            assert!(failures.is_empty());
            assert!(client.is_enabled());
            assert_eq!(register_calls.load(Ordering::Relaxed), 1);
        }

        #[tokio::test]
        async fn later_disable_releases_reused_grab() {
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let os_registered = Arc::clone(&backend.registered);
            let client = start_supervised(backend, noop_publisher());
            client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);
            client.disable().await.unwrap_err();
            client.enable().await.unwrap();
            fail_unregister.store(false, Ordering::Relaxed);

            client.disable().await.unwrap();

            assert!(os_registered.lock().unwrap().is_empty());
        }

        #[tokio::test]
        async fn retry_releases_grab_of_removed_binding() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let os_registered = Arc::clone(&backend.registered);
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let id = client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);
            client.disable().await.unwrap_err();
            fail_unregister.store(false, Ordering::Relaxed);

            client.unregister(id).await.unwrap();
            client.disable().await.unwrap();

            assert!(os_registered.lock().unwrap().is_empty());
            assert_eq!(publisher.count_kind(event_kinds::ENGINE_DISABLED), 1);
        }

        #[tokio::test]
        async fn retry_releases_grab_of_refused_removal() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let fail_unregister = Arc::clone(&backend.fail_unregister);
            let os_registered = Arc::clone(&backend.registered);
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let id = client.register(combo("Ctrl+F1")).await.unwrap();
            fail_unregister.store(true, Ordering::Relaxed);
            client.disable().await.unwrap_err();
            client.unregister(id).await.unwrap_err();
            fail_unregister.store(false, Ordering::Relaxed);

            client.disable().await.unwrap();

            assert!(os_registered.lock().unwrap().is_empty());
            assert_eq!(publisher.count_kind(event_kinds::ENGINE_DISABLED), 1);
        }
    }

    mod enable_failed_event {
        use super::*;

        #[tokio::test]
        async fn lists_refused_combos() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            client.register(combo("Alt+X")).await.unwrap();
            client.register(combo("Ctrl+F1")).await.unwrap();

            client.disable().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());
            client.enable().await.unwrap();

            let ev = publisher
                .find_kind(event_kinds::ENGINE_ENABLE_FAILED)
                .unwrap();
            assert_eq!(ev.payload, serde_json::json!({ "combos": ["Alt+X"] }));
        }

        #[tokio::test]
        async fn absent_when_nothing_refused() {
            let publisher = CapturingPublisher::shared();
            let (backend, _tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            client.register(combo("Ctrl+F1")).await.unwrap();

            client.disable().await.unwrap();
            client.enable().await.unwrap();

            assert!(!publisher.has_kind(event_kinds::ENGINE_ENABLE_FAILED));
        }
    }

    mod hold {
        use super::*;

        #[tokio::test]
        async fn observed_release_carries_press_cause_with_duration() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();

            press(&inject_tx, id, &c).await;
            let press_id = publisher.find_kind(event_kinds::GLOBAL_PRESSED).unwrap().id;
            release(&inject_tx, id, &c).await;

            let ev = released_event(&publisher);
            assert_eq!(ev.caused_by, Some(press_id));
            assert_eq!(ev.payload["synthesized"], false);
            assert_eq!(ev.payload["combo"], "Ctrl+F1");
            assert!(ev.payload["hold_ms"].as_u64().is_some());
        }

        #[tokio::test]
        async fn release_without_open_hold_publishes_nothing() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();

            release(&inject_tx, id, &c).await;

            assert!(!publisher.has_kind(event_kinds::GLOBAL_RELEASED));
        }

        #[tokio::test]
        async fn press_after_release_publishes_again() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();

            press(&inject_tx, id, &c).await;
            release(&inject_tx, id, &c).await;
            press(&inject_tx, id, &c).await;

            assert_eq!(publisher.count_kind(event_kinds::GLOBAL_PRESSED), 2);
        }
    }

    mod open_hold {
        use super::*;

        #[tokio::test]
        async fn engine_disable_closes_with_synthesized_release() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new_delivery_gate_only();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            press(&inject_tx, id, &c).await;

            client.disable().await.unwrap();

            assert_eq!(released_event(&publisher).payload["synthesized"], true);
        }

        #[tokio::test]
        async fn unregister_closes_with_synthesized_release() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            press(&inject_tx, id, &c).await;

            client.unregister(id).await.unwrap();

            assert_eq!(released_event(&publisher).payload["synthesized"], true);
        }

        #[tokio::test]
        async fn backend_restart_closes_with_synthesized_release() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let restart_tx = backend.restart_tx.clone();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            press(&inject_tx, id, &c).await;

            restart_tx.send(()).await.unwrap();
            wait_for_kind(&publisher, event_kinds::GLOBAL_RELEASED).await;

            assert_eq!(released_event(&publisher).payload["synthesized"], true);
        }

        #[tokio::test]
        async fn fired_channel_close_closes_with_synthesized_release() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            press(&inject_tx, id, &c).await;

            drop(inject_tx);
            wait_for_kind(&publisher, event_kinds::GLOBAL_RELEASED).await;

            assert_eq!(released_event(&publisher).payload["synthesized"], true);
        }

        #[tokio::test]
        async fn release_open_holds_closes_with_synthesized_release() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            press(&inject_tx, id, &c).await;

            client.release_open_holds();

            assert_eq!(released_event(&publisher).payload["synthesized"], true);
        }

        #[tokio::test]
        async fn ignores_stale_release_after_synthesized_one() {
            let publisher = CapturingPublisher::shared();
            let (backend, inject_tx) = MockPortalBackend::new();
            let client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            press(&inject_tx, id, &c).await;

            client.unregister(id).await.unwrap();
            release(&inject_tx, id, &c).await;

            assert_eq!(publisher.count_kind(event_kinds::GLOBAL_RELEASED), 1);
        }
    }

    #[cfg(target_os = "linux")]
    mod lost_session {
        use super::*;

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn publishes_portal_unavailable_with_reason() {
            let publisher = CapturingPublisher::shared();
            let (backend, _inject_tx) = MockPortalBackend::new();
            let session_tx = backend.session_tx.clone();
            let _client =
                start_supervised(backend, Arc::clone(&publisher) as Arc<dyn EventPublisher>);

            session_tx
                .send(crate::backend::BackendSessionEvent::Lost(
                    "CreateSession failed: timed out".to_owned(),
                ))
                .await
                .unwrap();
            wait_for_kind(&publisher, event_kinds::PORTAL_UNAVAILABLE).await;

            let ev = publisher
                .find_kind(event_kinds::PORTAL_UNAVAILABLE)
                .unwrap();
            assert_eq!(
                (&ev.payload["reason"], &ev.payload["detail"]),
                (
                    &serde_json::json!("shortcuts_session_lost"),
                    &serde_json::json!("CreateSession failed: timed out")
                )
            );
        }
    }

    #[cfg(target_os = "linux")]
    mod backend_tile {
        use super::*;

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn goes_inactive_on_session_loss() {
            let (backend, _inject_tx) = MockPortalBackend::new();
            let session_tx = backend.session_tx.clone();
            let client = start_supervised(backend, noop_publisher());
            let mut stream = forge_platform_core::BuiltinHealth::stream(&*client);
            assert_eq!(backend_tile(&client), Some((true, None)));

            session_tx
                .send(crate::backend::BackendSessionEvent::Lost(
                    "bind failed".to_owned(),
                ))
                .await
                .unwrap();
            next_backend_delta(&mut stream).await;

            assert_eq!(
                backend_tile(&client),
                Some((
                    false,
                    Some(HealthText::Text(
                        forge_types::VerbatimText::new("bind failed").into(),
                    )),
                ))
            );
        }

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn goes_active_again_on_restore() {
            let (backend, _inject_tx) = MockPortalBackend::new();
            let session_tx = backend.session_tx.clone();
            let client = start_supervised(backend, noop_publisher());
            let mut stream = forge_platform_core::BuiltinHealth::stream(&*client);
            session_tx
                .send(crate::backend::BackendSessionEvent::Lost(
                    "bind failed".to_owned(),
                ))
                .await
                .unwrap();
            next_backend_delta(&mut stream).await;

            session_tx
                .send(crate::backend::BackendSessionEvent::Restored)
                .await
                .unwrap();
            next_backend_delta(&mut stream).await;

            assert_eq!(backend_tile(&client), Some((true, None)));
        }

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn pushes_inactive_delta_on_session_loss() {
            use forge_platform_core::{BuiltinHealth, HealthValue};
            use tokio_stream::StreamExt;

            let (backend, _inject_tx) = MockPortalBackend::new();
            let session_tx = backend.session_tx.clone();
            let client = start_supervised(backend, noop_publisher());
            let mut stream = client.stream();

            session_tx
                .send(crate::backend::BackendSessionEvent::Lost(
                    "bind failed".to_owned(),
                ))
                .await
                .unwrap();
            let delta = stream.next().await.unwrap();

            assert_eq!(delta.metric, crate::health::BACKEND_METRIC);
            assert!(matches!(
                delta.new_value,
                HealthValue::Status { active: false, detail: Some(ref d), .. }
                    if *d == HealthText::Text(forge_types::VerbatimText::new("bind failed").into())
            ));
        }
    }

    mod health_snapshot {
        use super::*;

        #[tokio::test]
        async fn observed_release_leaves_it_unstamped() {
            let (backend, inject_tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            press(&inject_tx, id, &c).await;

            release(&inject_tx, id, &c).await;

            assert!(client.last_synthesized_release().is_none());
        }

        #[tokio::test]
        async fn synthesized_release_stamps_it() {
            let (backend, inject_tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());
            let c = combo("Ctrl+F1");
            let id = client.register(c.clone()).await.unwrap();
            press(&inject_tx, id, &c).await;

            client.release_open_holds();

            assert!(client.last_synthesized_release().is_some());
        }
    }

    mod hold_ceiling {
        use rstest::rstest;

        use super::*;

        // Why: a stored zero means "ceiling off", never "release every hold at once".
        #[rstest]
        #[case::zero_off(Some(0), None)]
        #[case::none_off(None, None)]
        #[case::one_second(Some(1), Some(Duration::from_secs(1)))]
        #[case::thirty_seconds(Some(30), Some(Duration::from_secs(30)))]
        #[tokio::test]
        async fn setter_sets_ceiling(
            #[case] secs: Option<u64>,
            #[case] expected: Option<Duration>,
        ) {
            let client = HotkeyClient::new_for_test(BackendTier::Native);

            client.set_hold_ceiling(secs);

            assert_eq!(client.hold_ceiling(), expected);
        }
    }

    mod without_supervisor {
        use super::*;

        #[tokio::test]
        async fn disable_fails_supervisor_unavailable() {
            let client = HotkeyClient::new_for_test(BackendTier::Native);

            assert!(matches!(
                client.disable().await,
                Err(HotkeyError::SupervisorUnavailable)
            ));
        }

        #[tokio::test]
        async fn enable_fails_supervisor_unavailable() {
            let client = HotkeyClient::new_for_test(BackendTier::Native);

            assert!(matches!(
                client.enable().await,
                Err(HotkeyError::SupervisorUnavailable)
            ));
        }

        #[tokio::test]
        async fn failed_disable_leaves_engine_enabled() {
            let client = HotkeyClient::new_for_test(BackendTier::Native);

            client.disable().await.unwrap_err();

            assert!(client.is_enabled());
        }
    }
}
