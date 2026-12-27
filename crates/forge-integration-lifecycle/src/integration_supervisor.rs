use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_platform_core::LiveViewerSource;
use forge_storage::{
    SettingsRepo, StorageError, resolve_integration_enabled, set_integration_enabled,
};
use forge_types::{IntegrationId, MessageCode, MessageRef, PlatformId};
use futures_util::future::{BoxFuture, join_all};
use tokio::sync::{mpsc, oneshot, watch};

use crate::lifecycle_messages::{
    INTEGRATION_ARG, SECONDS_ARG, SIGNED_OUT, START_INTERRUPTED, START_TIMED_OUT, STATE_NOT_SAVED,
};
use crate::{IntegrationGate, IntegrationStartError, StartFailureCategory};
use forge_audience_state::LiveViewerAggregatorHandle;

const DEFAULT_TEARDOWN_GRACE: Duration = Duration::from_secs(5);
const TEARDOWN_MARGIN: Duration = Duration::from_secs(5);
const START_BOUND: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq)]
pub enum LifecycleState {
    Disabled,
    Starting,
    Running,
    Stopping,
    Failed(IntegrationStartError),
}

impl LifecycleState {
    pub fn is_settled(&self) -> bool {
        !matches!(self, Self::Starting | Self::Stopping)
    }

    fn is_retired(&self) -> bool {
        matches!(self, Self::Disabled | Self::Failed(_))
    }
}

pub type LifecycleStates = BTreeMap<IntegrationId, LifecycleState>;

pub struct RunningIntegration<O> {
    object: Option<O>,
    viewers: Option<(PlatformId, Box<dyn LiveViewerSource>)>,
    teardown: Option<BoxFuture<'static, ()>>,
}

impl<O> RunningIntegration<O> {
    pub fn idle() -> Self {
        Self {
            object: None,
            viewers: None,
            teardown: None,
        }
    }

    pub fn with_object(mut self, object: O) -> Self {
        self.object = Some(object);
        self
    }

    pub fn with_viewers(mut self, platform: PlatformId, source: Box<dyn LiveViewerSource>) -> Self {
        self.viewers = Some((platform, source));
        self
    }

    pub fn with_teardown(mut self, teardown: BoxFuture<'static, ()>) -> Self {
        self.teardown = Some(teardown);
        self
    }
}

#[async_trait]
pub trait IntegrationFactory<O>: Send + Sync {
    fn id(&self) -> IntegrationId;
    fn teardown_grace(&self) -> Duration {
        DEFAULT_TEARDOWN_GRACE
    }
    async fn is_configured(&self) -> Result<bool, StorageError>;
    async fn start(&self) -> Result<RunningIntegration<O>, IntegrationStartError>;
}

pub trait IntegrationObjects<O>: Send + Sync {
    fn install(&self, object: O);
    fn remove(&self, id: &IntegrationId);
    fn get(&self, id: &IntegrationId) -> Option<O>;
}

struct Desire {
    enabled: Option<bool>,
    rebuild: bool,
    settled: Option<oneshot::Sender<LifecycleState>>,
}

struct Retained {
    viewer_platform: Option<PlatformId>,
    teardown: Option<BoxFuture<'static, ()>>,
}

struct SlotHost<O> {
    gate: IntegrationGate,
    objects: Arc<dyn IntegrationObjects<O>>,
    live_viewers: LiveViewerAggregatorHandle,
    states: Arc<watch::Sender<LifecycleStates>>,
}

impl<O> Clone for SlotHost<O> {
    fn clone(&self) -> Self {
        Self {
            gate: self.gate.clone(),
            objects: Arc::clone(&self.objects),
            live_viewers: self.live_viewers.clone(),
            states: Arc::clone(&self.states),
        }
    }
}

impl<O> SlotHost<O> {
    fn publish(&self, id: &IntegrationId, state: LifecycleState) {
        self.states.send_modify(|states| {
            states.insert(id.clone(), state);
        });
    }

    fn install(&self, id: &IntegrationId, running: RunningIntegration<O>) -> Retained {
        let viewer_platform = running.viewers.map(|(platform, source)| {
            self.live_viewers.register(platform, source);
            platform
        });
        if let Some(object) = running.object {
            self.objects.install(object);
        }
        self.gate.enable(id);
        Retained {
            viewer_platform,
            teardown: running.teardown,
        }
    }

    async fn retire(&self, id: &IntegrationId, retained: Retained, teardown_bound: Duration) {
        self.objects.remove(id);
        if let Some(platform) = retained.viewer_platform {
            self.live_viewers.unregister(platform);
        }
        if let Some(teardown) = retained.teardown {
            let mut teardown = tokio::spawn(teardown);
            if tokio::time::timeout(teardown_bound, &mut teardown)
                .await
                .is_err()
            {
                teardown.abort();
                tracing::warn!(integration = %id, "integration shutdown overran its bound; aborted it");
            }
        }
    }
}

async fn run_slot<O>(
    id: IntegrationId,
    factory: Arc<dyn IntegrationFactory<O>>,
    host: SlotHost<O>,
    mut desires: mpsc::UnboundedReceiver<Desire>,
) {
    let teardown_bound = factory.teardown_grace().saturating_add(TEARDOWN_MARGIN);
    let mut desired = false;
    let mut retained: Option<Retained> = None;
    let mut current = LifecycleState::Disabled;
    while let Some(first) = desires.recv().await {
        let mut rebuild = false;
        let mut waiters = Vec::new();
        let mut absorb = |desire: Desire| {
            if let Some(enabled) = desire.enabled {
                desired = enabled;
            }
            rebuild |= desire.rebuild;
            waiters.extend(desire.settled);
        };
        absorb(first);
        while let Ok(next) = desires.try_recv() {
            absorb(next);
        }

        if !desired {
            host.gate.disable(id.clone());
            if let Some(live) = retained.take() {
                host.publish(&id, LifecycleState::Stopping);
                host.retire(&id, live, teardown_bound).await;
            }
            current = LifecycleState::Disabled;
        } else if retained.is_none() || rebuild {
            if let Some(live) = retained.take() {
                host.publish(&id, LifecycleState::Stopping);
                host.retire(&id, live, teardown_bound).await;
            }
            host.publish(&id, LifecycleState::Starting);
            let started = tokio::time::timeout(START_BOUND, factory.start())
                .await
                .unwrap_or_else(|_| Err(start_timed_out(&id)));
            current = match started {
                Ok(running) => {
                    retained = Some(host.install(&id, running));
                    LifecycleState::Running
                }
                Err(reason) => {
                    tracing::warn!(integration = %id, error = %reason, "integration failed to start");
                    host.gate.disable(id.clone());
                    LifecycleState::Failed(reason)
                }
            };
        }
        host.publish(&id, current.clone());
        for waiter in waiters {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the requester may stop waiting for the reply"
            )]
            let _ = waiter.send(current.clone());
        }
    }
    if let Some(live) = retained.take() {
        host.retire(&id, live, teardown_bound).await;
    }
}

fn about_integration(code: MessageCode, id: &IntegrationId) -> MessageRef {
    MessageRef::new(code).with_arg(INTEGRATION_ARG, id.clone())
}

fn start_timed_out(id: &IntegrationId) -> IntegrationStartError {
    IntegrationStartError::new(
        StartFailureCategory::Unreachable,
        about_integration(START_TIMED_OUT, id).with_arg(SECONDS_ARG, START_BOUND.as_secs()),
    )
}

struct SupervisorInner<O> {
    rt_handle: tokio::runtime::Handle,
    settings: Arc<dyn SettingsRepo>,
    objects: Arc<dyn IntegrationObjects<O>>,
    factories: Vec<Arc<dyn IntegrationFactory<O>>>,
    slots: HashMap<IntegrationId, mpsc::UnboundedSender<Desire>>,
    states: watch::Receiver<LifecycleStates>,
}

pub struct IntegrationSupervisor<O> {
    inner: Arc<SupervisorInner<O>>,
}

impl<O> Clone for IntegrationSupervisor<O> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<O: Send + 'static> IntegrationSupervisor<O> {
    pub fn launch(
        factories: Vec<Arc<dyn IntegrationFactory<O>>>,
        settings: Arc<dyn SettingsRepo>,
        gate: IntegrationGate,
        objects: Arc<dyn IntegrationObjects<O>>,
        live_viewers: LiveViewerAggregatorHandle,
    ) -> Self {
        let initial: LifecycleStates = factories
            .iter()
            .map(|factory| (factory.id(), LifecycleState::Disabled))
            .collect();
        let (states_tx, states) = watch::channel(initial);
        let host = SlotHost {
            gate,
            objects: Arc::clone(&objects),
            live_viewers,
            states: Arc::new(states_tx),
        };
        let mut slots = HashMap::new();
        for factory in &factories {
            let id = factory.id();
            host.gate.disable(id.clone());
            let (desires_tx, desires_rx) = mpsc::unbounded_channel();
            tokio::spawn(run_slot(
                id.clone(),
                Arc::clone(factory),
                host.clone(),
                desires_rx,
            ));
            slots.insert(id, desires_tx);
        }
        Self {
            inner: Arc::new(SupervisorInner {
                rt_handle: tokio::runtime::Handle::current(),
                settings,
                objects,
                factories,
                slots,
                states,
            }),
        }
    }

    pub async fn boot(&self) {
        let pending = self.inner.factories.iter().map(|factory| {
            let factory = Arc::clone(factory);
            let supervisor = self.clone();
            async move {
                let id = factory.id();
                let enabled = match resolve_integration_enabled(
                    supervisor.inner.settings.as_ref(),
                    &id,
                    factory.is_configured(),
                )
                .await
                {
                    Ok(enabled) => enabled,
                    Err(e) => {
                        tracing::warn!(integration = %id, error = %e, "could not resolve whether the integration is enabled");
                        factory.is_configured().await.unwrap_or(false)
                    }
                };
                supervisor.desire(&id, Some(enabled), false).await;
            }
        });
        join_all(pending).await;
    }

    pub fn slot(&self, id: &IntegrationId) -> Option<IntegrationSlot<O>> {
        self.inner.slots.contains_key(id).then(|| IntegrationSlot {
            supervisor: self.clone(),
            id: id.clone(),
        })
    }
}

impl<O> IntegrationSupervisor<O> {
    pub fn state_of(&self, id: &IntegrationId) -> LifecycleState {
        self.inner
            .states
            .borrow()
            .get(id)
            .cloned()
            .unwrap_or(LifecycleState::Disabled)
    }

    pub fn watch(&self) -> LifecycleWatch {
        LifecycleWatch(self.inner.states.clone())
    }

    pub async fn shutdown(&self, budget: Duration) {
        let retired = self
            .inner
            .slots
            .keys()
            .map(|id| self.desire(id, Some(false), false));
        if tokio::time::timeout(budget, join_all(retired))
            .await
            .is_err()
        {
            let unfinished: Vec<&IntegrationId> = self
                .inner
                .slots
                .keys()
                .filter(|id| !self.state_of(id).is_retired())
                .collect();
            tracing::warn!(?budget, ?unfinished, "integrations did not retire in time");
        }
    }

    async fn desire(
        &self,
        id: &IntegrationId,
        enabled: Option<bool>,
        rebuild: bool,
    ) -> LifecycleState {
        let Some(slot) = self.inner.slots.get(id) else {
            return LifecycleState::Disabled;
        };
        let (settled_tx, settled_rx) = oneshot::channel();
        let desire = Desire {
            enabled,
            rebuild,
            settled: Some(settled_tx),
        };
        if slot.send(desire).is_err() {
            return self.state_of(id);
        }
        settled_rx.await.unwrap_or_else(|_| self.state_of(id))
    }
}

pub struct LifecycleWatch(watch::Receiver<LifecycleStates>);

impl LifecycleWatch {
    pub fn current(&mut self) -> LifecycleStates {
        self.0.borrow_and_update().clone()
    }

    pub async fn changed(&mut self) -> Option<LifecycleStates> {
        self.0.changed().await.ok()?;
        Some(self.0.borrow_and_update().clone())
    }

    pub async fn until_all_settled(mut self) {
        let mut states = self.current();
        while !states.values().all(LifecycleState::is_settled) {
            match self.changed().await {
                Some(next) => states = next,
                None => return,
            }
        }
    }
}

pub struct IntegrationSlot<O> {
    supervisor: IntegrationSupervisor<O>,
    id: IntegrationId,
}

impl<O> Clone for IntegrationSlot<O> {
    fn clone(&self) -> Self {
        Self {
            supervisor: self.supervisor.clone(),
            id: self.id.clone(),
        }
    }
}

impl<O> IntegrationSlot<O> {
    pub fn state(&self) -> LifecycleState {
        self.supervisor.state_of(&self.id)
    }

    pub fn id(&self) -> &IntegrationId {
        &self.id
    }

    pub fn watch(&self) -> LifecycleWatch {
        self.supervisor.watch()
    }

    pub async fn set_enabled(
        &self,
        enabled: bool,
    ) -> Result<LifecycleState, IntegrationStartError> {
        self.persist_enabled(enabled).await?;
        Ok(self.supervisor.desire(&self.id, Some(enabled), false).await)
    }

    pub async fn activate(&self) -> Result<O, IntegrationStartError> {
        self.persist_enabled(true).await?;
        match self.supervisor.desire(&self.id, Some(true), true).await {
            LifecycleState::Running => {
                self.supervisor.inner.objects.get(&self.id).ok_or_else(|| {
                    IntegrationStartError::new(
                        StartFailureCategory::Credentials,
                        about_integration(SIGNED_OUT, &self.id),
                    )
                })
            }
            LifecycleState::Failed(error) => Err(error),
            other => {
                tracing::warn!(integration = %self.id, state = ?other, "activation settled without a running integration");
                Err(IntegrationStartError::new(
                    StartFailureCategory::Internal,
                    about_integration(START_INTERRUPTED, &self.id),
                ))
            }
        }
    }

    async fn persist_enabled(&self, enabled: bool) -> Result<(), IntegrationStartError> {
        set_integration_enabled(self.supervisor.inner.settings.as_ref(), &self.id, enabled)
            .await
            .map_err(|e| {
                tracing::warn!(integration = %self.id, error = %e, "could not save whether the integration is enabled");
                IntegrationStartError::new(
                    StartFailureCategory::Internal,
                    about_integration(STATE_NOT_SAVED, &self.id),
                )
            })
    }

    pub async fn rebuild(&self) -> LifecycleState {
        self.supervisor.desire(&self.id, None, true).await
    }
}

impl<O: Send + 'static> IntegrationSlot<O> {
    pub fn request_enable(&self) {
        if matches!(
            self.state(),
            LifecycleState::Running | LifecycleState::Starting
        ) {
            return;
        }
        let slot = self.clone();
        self.supervisor.inner.rt_handle.spawn(async move {
            if let Err(e) = slot.set_enabled(true).await {
                tracing::warn!(integration = %slot.id, error = %e, "could not enable the integration");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_storage::settings::core_settings::INTEGRATION_ENABLED;
    use forge_storage::test_support::MemorySettings;

    use super::*;
    use forge_audience_state::spawn_live_viewer_aggregator;
    use forge_bus::TaskGroup;
    use rstest::rstest;

    const FAKE_GRACE: Duration = Duration::from_secs(3);

    fn token_rejected() -> IntegrationStartError {
        IntegrationStartError::new(
            StartFailureCategory::Credentials,
            MessageRef::upstream_failure(forge_types::UpstreamDetail::from_redacted(
                "token rejected",
            )),
        )
    }

    fn enabled_key(id: &IntegrationId) -> String {
        INTEGRATION_ENABLED.member_key(id.as_str()).unwrap()
    }

    fn stored_value(settings: &MemorySettings, id: &IntegrationId) -> Option<String> {
        settings.row(&enabled_key(id)).map(|row| row.value)
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FakeObject {
        id: IntegrationId,
        generation: usize,
    }

    #[derive(Default)]
    struct FakeObjects(Mutex<HashMap<IntegrationId, FakeObject>>);

    impl IntegrationObjects<FakeObject> for FakeObjects {
        fn install(&self, object: FakeObject) {
            self.0.lock().unwrap().insert(object.id.clone(), object);
        }
        fn remove(&self, id: &IntegrationId) {
            self.0.lock().unwrap().remove(id);
        }
        fn get(&self, id: &IntegrationId) -> Option<FakeObject> {
            self.0.lock().unwrap().get(id).cloned()
        }
    }

    #[derive(Default)]
    struct Behaviour {
        configured: bool,
        hold_start: Option<oneshot::Receiver<()>>,
        fail_once: Option<IntegrationStartError>,
        teardown_hangs: bool,
        teardown_delay: Option<Duration>,
        installs_object: bool,
    }

    struct FakeFactory {
        id: IntegrationId,
        behaviour: Mutex<Behaviour>,
        starts: AtomicUsize,
        teardowns: Arc<AtomicUsize>,
        finished_teardowns: Arc<AtomicUsize>,
        held_by_tasks: Arc<()>,
        held_by_teardown: Arc<()>,
    }

    impl FakeFactory {
        fn new(id: &'static str, behaviour: Behaviour) -> Arc<Self> {
            Arc::new(Self {
                id: IntegrationId::from_static(id),
                behaviour: Mutex::new(behaviour),
                starts: AtomicUsize::new(0),
                teardowns: Arc::new(AtomicUsize::new(0)),
                finished_teardowns: Arc::new(AtomicUsize::new(0)),
                held_by_tasks: Arc::new(()),
                held_by_teardown: Arc::new(()),
            })
        }

        fn starts(&self) -> usize {
            self.starts.load(Ordering::SeqCst)
        }

        fn teardowns(&self) -> usize {
            self.teardowns.load(Ordering::SeqCst)
        }

        fn live_tasks(&self) -> usize {
            Arc::strong_count(&self.held_by_tasks) - 1
        }

        fn finished_teardowns(&self) -> usize {
            self.finished_teardowns.load(Ordering::SeqCst)
        }

        fn live_teardowns(&self) -> usize {
            Arc::strong_count(&self.held_by_teardown) - 1
        }
    }

    #[async_trait]
    impl IntegrationFactory<FakeObject> for FakeFactory {
        fn id(&self) -> IntegrationId {
            self.id.clone()
        }

        fn teardown_grace(&self) -> Duration {
            FAKE_GRACE
        }

        async fn is_configured(&self) -> Result<bool, StorageError> {
            Ok(self.behaviour.lock().unwrap().configured)
        }

        async fn start(&self) -> Result<RunningIntegration<FakeObject>, IntegrationStartError> {
            let generation = self.starts.fetch_add(1, Ordering::SeqCst) + 1;
            let (hold, failure) = {
                let mut behaviour = self.behaviour.lock().unwrap();
                (behaviour.hold_start.take(), behaviour.fail_once.take())
            };
            if let Some(hold) = hold {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "only completion matters here"
                )]
                let _ = hold.await;
            }
            if let Some(reason) = failure {
                return Err(reason);
            }
            let mut tasks = TaskGroup::default();
            let held = Arc::clone(&self.held_by_tasks);
            tasks.track(tokio::spawn(async move {
                let _held = held;
                std::future::pending::<()>().await;
            }));
            let teardowns = Arc::clone(&self.teardowns);
            let finished = Arc::clone(&self.finished_teardowns);
            let held_by_teardown = Arc::clone(&self.held_by_teardown);
            let (hangs, delay) = {
                let behaviour = self.behaviour.lock().unwrap();
                (behaviour.teardown_hangs, behaviour.teardown_delay)
            };
            let running = RunningIntegration::idle().with_teardown(Box::pin(async move {
                let _held = held_by_teardown;
                tasks.abort_all();
                teardowns.fetch_add(1, Ordering::SeqCst);
                if hangs {
                    std::future::pending::<()>().await;
                }
                if let Some(delay) = delay {
                    tokio::time::sleep(delay).await;
                }
                finished.fetch_add(1, Ordering::SeqCst);
            }));
            if self.behaviour.lock().unwrap().installs_object {
                return Ok(running.with_object(FakeObject {
                    id: self.id.clone(),
                    generation,
                }));
            }
            Ok(running)
        }
    }

    struct Harness {
        supervisor: IntegrationSupervisor<FakeObject>,
        settings: Arc<MemorySettings>,
        gate: IntegrationGate,
        objects: Arc<FakeObjects>,
    }

    impl Harness {
        fn launch(factory: &Arc<FakeFactory>) -> Self {
            let settings = Arc::new(MemorySettings::new());
            let gate = IntegrationGate::new();
            let objects = Arc::new(FakeObjects::default());
            let supervisor = IntegrationSupervisor::launch(
                vec![Arc::clone(factory) as Arc<dyn IntegrationFactory<FakeObject>>],
                Arc::clone(&settings) as Arc<dyn SettingsRepo>,
                gate.clone(),
                Arc::clone(&objects) as Arc<dyn IntegrationObjects<FakeObject>>,
                spawn_live_viewer_aggregator(&forge_net::TaskOwner::new()),
            );
            Self {
                supervisor,
                settings,
                gate,
                objects,
            }
        }

        fn slot(&self, factory: &FakeFactory) -> IntegrationSlot<FakeObject> {
            self.supervisor.slot(&factory.id).expect("declared slot")
        }
    }

    async fn settle_tasks(done: impl Fn() -> bool) -> bool {
        for _ in 0..200 {
            if done() {
                return true;
            }
            tokio::task::yield_now().await;
        }
        done()
    }

    async fn toggle_while_starting(final_enabled: bool) -> (Arc<FakeFactory>, Harness) {
        let (release, hold) = oneshot::channel();
        let factory = FakeFactory::new(
            "twitch",
            Behaviour {
                hold_start: Some(hold),
                ..Behaviour::default()
            },
        );
        let harness = Harness::launch(&factory);
        let slot = harness.slot(&factory);
        let first = tokio::spawn({
            let slot = slot.clone();
            async move { slot.set_enabled(true).await }
        });
        assert!(
            settle_tasks(|| factory.starts() == 1).await,
            "start never began"
        );

        let mut toggles = Vec::new();
        for enabled in [false, true, false, true, final_enabled] {
            let slot = slot.clone();
            toggles.push(tokio::spawn(async move { slot.set_enabled(enabled).await }));
            for _ in 0..8 {
                tokio::task::yield_now().await;
            }
        }
        assert_eq!(
            harness.supervisor.state_of(&factory.id),
            LifecycleState::Starting
        );
        release.send(()).unwrap();

        first.await.unwrap().unwrap();
        for toggle in toggles {
            toggle.await.unwrap().unwrap();
        }
        (factory, harness)
    }

    fn launch_all(factories: &[&Arc<FakeFactory>]) -> Harness {
        let settings = Arc::new(MemorySettings::new());
        let gate = IntegrationGate::new();
        let objects = Arc::new(FakeObjects::default());
        let supervisor = IntegrationSupervisor::launch(
            factories
                .iter()
                .map(|factory| Arc::clone(factory) as Arc<dyn IntegrationFactory<FakeObject>>)
                .collect(),
            Arc::clone(&settings) as Arc<dyn SettingsRepo>,
            gate.clone(),
            Arc::clone(&objects) as Arc<dyn IntegrationObjects<FakeObject>>,
            spawn_live_viewer_aggregator(&forge_net::TaskOwner::new()),
        );
        Harness {
            supervisor,
            settings,
            gate,
            objects,
        }
    }

    const SHUTDOWN_BUDGET: Duration = Duration::from_millis(25);
    const AMPLE_SHUTDOWN_BUDGET: Duration = Duration::from_secs(3600);

    fn installing(id: &'static str) -> Arc<FakeFactory> {
        FakeFactory::new(
            id,
            Behaviour {
                installs_object: true,
                ..Behaviour::default()
            },
        )
    }

    fn paused_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
    }

    fn overrun_lines(lines: &[forge_test_support::log_capture::CapturedLine]) -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.mentions("integrations did not retire in time"))
            .filter_map(|line| line.field("unfinished").map(str::to_owned))
            .collect()
    }

    async fn boot_with(stored: Option<bool>, configured: bool) -> (Arc<FakeFactory>, Harness) {
        let factory = FakeFactory::new(
            "twitch",
            Behaviour {
                configured,
                ..Behaviour::default()
            },
        );
        let harness = Harness::launch(&factory);
        if let Some(value) = stored {
            harness
                .settings
                .seed_family(&INTEGRATION_ENABLED, factory.id.as_str(), &value)
                .unwrap();
        }
        harness.supervisor.boot().await;
        (factory, harness)
    }

    #[tokio::test]
    async fn undeclared_integration_has_no_slot() {
        let factory = FakeFactory::new("twitch", Behaviour::default());
        let harness = Harness::launch(&factory);

        assert!(
            harness
                .supervisor
                .slot(&IntegrationId::from_static("obs"))
                .is_none()
        );
    }
    #[tokio::test(start_paused = true)]
    async fn until_all_settled_waits_for_start_in_progress() {
        let (release, hold) = oneshot::channel();
        let factory = FakeFactory::new(
            "twitch",
            Behaviour {
                hold_start: Some(hold),
                ..Behaviour::default()
            },
        );
        let harness = Harness::launch(&factory);
        let slot = harness.slot(&factory);
        let starting = tokio::spawn(async move { slot.set_enabled(true).await });
        assert!(
            settle_tasks(|| factory.starts() == 1).await,
            "start never began"
        );
        let settled = tokio::spawn(harness.supervisor.watch().until_all_settled());
        let waited_while_starting = !settle_tasks(|| settled.is_finished()).await;

        release.send(()).unwrap();
        starting.await.unwrap().unwrap();

        let resolved = tokio::time::timeout(forge_test_support::HANG_GUARD, settled)
            .await
            .is_ok();
        assert_eq!((waited_while_starting, resolved), (true, true));
    }
    #[tokio::test]
    async fn repeated_enable_disable_cycles_leave_no_task_alive() {
        let factory = FakeFactory::new("twitch", Behaviour::default());
        let harness = Harness::launch(&factory);
        let slot = harness.slot(&factory);

        for cycle in 0..3 {
            slot.set_enabled(true).await.unwrap();
            assert!(
                settle_tasks(|| factory.live_tasks() == 1).await,
                "cycle {cycle}: the running instance owns exactly one task"
            );
            slot.set_enabled(false).await.unwrap();
            assert!(
                settle_tasks(|| factory.live_tasks() == 0).await,
                "cycle {cycle}: {} task(s) survived the disable",
                factory.live_tasks()
            );
        }
        assert_eq!((factory.starts(), factory.teardowns()), (3, 3));
    }

    mod launch {
        use super::*;

        #[tokio::test]
        async fn keeps_integration_disabled_with_steps_gated() {
            let factory = FakeFactory::new("twitch", Behaviour::default());

            let harness = Harness::launch(&factory);

            assert_eq!(
                harness.supervisor.state_of(&factory.id),
                LifecycleState::Disabled
            );
            assert!(harness.gate.is_disabled(&factory.id));
            assert_eq!(factory.starts(), 0);
        }
    }

    mod boot {
        use super::*;

        #[rstest]
        #[case::unset_configured(None, true, true)]
        #[case::unset_unconfigured(None, false, false)]
        #[case::stored_off_configured(Some(false), true, false)]
        #[case::stored_on_unconfigured(Some(true), false, true)]
        #[tokio::test]
        async fn starts_only_when_resolved_enabled(
            #[case] stored: Option<bool>,
            #[case] configured: bool,
            #[case] expect_running: bool,
        ) {
            let (factory, harness) = boot_with(stored, configured).await;

            assert_eq!(
                harness.supervisor.state_of(&factory.id) == LifecycleState::Running,
                expect_running
            );
            assert_eq!(factory.starts(), usize::from(expect_running));
        }

        #[rstest]
        #[case::unset_configured(None, true, "true")]
        #[case::unset_unconfigured(None, false, "false")]
        #[case::stored_off_configured(Some(false), true, "false")]
        #[case::stored_on_unconfigured(Some(true), false, "true")]
        #[tokio::test]
        async fn stores_resolved_choice(
            #[case] stored: Option<bool>,
            #[case] configured: bool,
            #[case] expected: &str,
        ) {
            let (factory, harness) = boot_with(stored, configured).await;

            assert_eq!(
                stored_value(&harness.settings, &factory.id).as_deref(),
                Some(expected)
            );
        }
    }

    mod enable {
        use super::*;

        #[tokio::test]
        async fn does_not_restart_running_integration() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);

            slot.set_enabled(true).await.unwrap();
            let again = slot.set_enabled(true).await.unwrap();

            assert_eq!(again, LifecycleState::Running);
            assert_eq!(factory.starts(), 1);
            assert_eq!(factory.teardowns(), 0);
        }

        #[tokio::test]
        async fn fails_without_starting_when_state_not_saved() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let settings = MemorySettings::new();
            settings.fail_writes(true);
            let supervisor = IntegrationSupervisor::launch(
                vec![Arc::clone(&factory) as Arc<dyn IntegrationFactory<FakeObject>>],
                Arc::new(settings) as Arc<dyn SettingsRepo>,
                IntegrationGate::new(),
                Arc::new(FakeObjects::default()) as Arc<dyn IntegrationObjects<FakeObject>>,
                spawn_live_viewer_aggregator(&forge_net::TaskOwner::new()),
            );
            let slot = supervisor.slot(&factory.id).expect("declared slot");

            let error = slot.set_enabled(true).await.unwrap_err();

            assert_eq!(
                (error.category(), error.message().code(), factory.starts()),
                (StartFailureCategory::Internal, &STATE_NOT_SAVED, 0)
            );
        }

        #[tokio::test]
        async fn runs_with_object_installed_behind_open_gate() {
            let factory = installing("discord");
            let harness = Harness::launch(&factory);

            let state = harness.slot(&factory).set_enabled(true).await.unwrap();

            assert_eq!(state, LifecycleState::Running);
            assert!(!harness.gate.is_disabled(&factory.id));
            assert!(harness.objects.get(&factory.id).is_some());
        }

        #[tokio::test]
        async fn stores_enabled_choice() {
            let factory = installing("discord");
            let harness = Harness::launch(&factory);

            harness.slot(&factory).set_enabled(true).await.unwrap();

            assert_eq!(
                stored_value(&harness.settings, &factory.id).as_deref(),
                Some("true")
            );
        }
    }

    mod disable {
        use super::*;

        #[tokio::test]
        async fn runs_no_teardown_when_stopped() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let harness = Harness::launch(&factory);

            let state = harness.slot(&factory).set_enabled(false).await.unwrap();

            assert_eq!(state, LifecycleState::Disabled);
            assert_eq!(factory.teardowns(), 0);
        }

        #[tokio::test]
        async fn tears_down_removing_object_behind_closed_gate() {
            let factory = installing("discord");
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();

            let state = slot.set_enabled(false).await.unwrap();

            assert_eq!(state, LifecycleState::Disabled);
            assert!(harness.gate.is_disabled(&factory.id));
            assert!(harness.objects.get(&factory.id).is_none());
            assert_eq!(factory.teardowns(), 1);
        }

        #[tokio::test]
        async fn stores_disabled_choice() {
            let factory = installing("discord");
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();

            slot.set_enabled(false).await.unwrap();

            assert_eq!(
                stored_value(&harness.settings, &factory.id).as_deref(),
                Some("false")
            );
        }
    }

    mod rebuild {
        use super::*;

        #[tokio::test]
        async fn replaces_running_instance() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();

            let state = slot.rebuild().await;

            assert_eq!(state, LifecycleState::Running);
            assert_eq!((factory.starts(), factory.teardowns()), (2, 1));
            assert!(settle_tasks(|| factory.live_tasks() == 1).await);
        }

        #[tokio::test]
        async fn leaves_disabled_integration_stopped() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let harness = Harness::launch(&factory);

            let state = harness.slot(&factory).rebuild().await;

            assert_eq!(state, LifecycleState::Disabled);
            assert_eq!(factory.starts(), 0);
        }

        #[tokio::test(start_paused = true)]
        async fn reports_stopping_then_starting_then_running() {
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    teardown_delay: Some(Duration::from_secs(1)),
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();
            let (release, hold) = oneshot::channel();
            factory.behaviour.lock().unwrap().hold_start = Some(hold);

            let rebuilding = tokio::spawn({
                let slot = slot.clone();
                async move { slot.rebuild().await }
            });
            assert!(settle_tasks(|| factory.teardowns() == 1).await);
            let during_teardown = slot.state();
            tokio::time::sleep(Duration::from_secs(2)).await;
            let during_start = slot.state();
            release.send(()).unwrap();
            let settled = rebuilding.await.unwrap();

            assert_eq!(
                (during_teardown, during_start, settled),
                (
                    LifecycleState::Stopping,
                    LifecycleState::Starting,
                    LifecycleState::Running
                )
            );
        }
    }

    mod toggle_during_start {
        use super::*;

        #[tokio::test]
        async fn coalesces_to_last_wish_without_restart() {
            let (factory, harness) = toggle_while_starting(true).await;

            assert_eq!(
                harness.supervisor.state_of(&factory.id),
                LifecycleState::Running
            );
            assert_eq!(factory.starts(), 1);
            assert_eq!(factory.teardowns(), 0);
            assert!(!harness.gate.is_disabled(&factory.id));
        }

        #[tokio::test]
        async fn disable_tears_fresh_instance_down_once_up() {
            let (factory, harness) = toggle_while_starting(false).await;

            assert_eq!(
                harness.supervisor.state_of(&factory.id),
                LifecycleState::Disabled
            );
            assert_eq!(factory.starts(), 1);
            assert_eq!(factory.teardowns(), 1);
            assert!(harness.gate.is_disabled(&factory.id));
            assert!(settle_tasks(|| factory.live_tasks() == 0).await);
        }
    }

    mod teardown {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn hung_one_is_abandoned_at_grace_plus_margin() {
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    teardown_hangs: true,
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();
            let bound = FAKE_GRACE + TEARDOWN_MARGIN;
            let began = tokio::time::Instant::now();

            let state = tokio::time::timeout(bound * 2, slot.set_enabled(false))
                .await
                .expect("disable must settle once the teardown bound passes")
                .unwrap();

            assert_eq!(state, LifecycleState::Disabled);
            assert_eq!(began.elapsed(), bound);
            assert!(harness.gate.is_disabled(&factory.id));
        }

        #[tokio::test(start_paused = true)]
        async fn finishes_when_within_grace_margin() {
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    teardown_delay: Some(FAKE_GRACE + Duration::from_millis(1)),
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();

            slot.set_enabled(false).await.unwrap();

            assert_eq!(factory.finished_teardowns(), 1);
        }

        #[rstest]
        #[case::hung(Behaviour { teardown_hangs: true, ..Behaviour::default() })]
        #[case::one_tick_past(Behaviour {
            teardown_delay: Some(FAKE_GRACE + TEARDOWN_MARGIN + Duration::from_millis(1)),
            ..Behaviour::default()
        })]
        #[tokio::test(start_paused = true)]
        async fn is_aborted_past_grace_plus_margin(#[case] behaviour: Behaviour) {
            let factory = FakeFactory::new("twitch", behaviour);
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();

            slot.set_enabled(false).await.unwrap();
            tokio::time::sleep(Duration::from_secs(1)).await;

            assert!(settle_tasks(|| factory.live_teardowns() == 0).await);
            assert_eq!(factory.finished_teardowns(), 0);
        }
    }

    mod start_bound {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn fails_hung_start_with_gate_closed() {
            let (_never_released, hold) = oneshot::channel();
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    hold_start: Some(hold),
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            let began = tokio::time::Instant::now();

            let state = harness.slot(&factory).set_enabled(true).await.unwrap();

            assert!(matches!(state, LifecycleState::Failed(_)), "{state:?}");
            assert_eq!(began.elapsed(), START_BOUND);
            assert!(harness.gate.is_disabled(&factory.id));
        }

        #[tokio::test(start_paused = true)]
        async fn reports_unreachable_timeout_naming_integration() {
            let (_never_released, hold) = oneshot::channel();
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    hold_start: Some(hold),
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);

            let state = harness.slot(&factory).set_enabled(true).await.unwrap();

            let LifecycleState::Failed(error) = state else {
                panic!("expected a failed start, got {state:?}");
            };
            assert_eq!(
                (
                    error.category(),
                    error.message().code(),
                    error.message().arg(INTEGRATION_ARG),
                    error.message().arg(SECONDS_ARG),
                ),
                (
                    StartFailureCategory::Unreachable,
                    &START_TIMED_OUT,
                    Some(&forge_types::MessageArg::Integration(factory.id.clone())),
                    Some(&forge_types::MessageArg::Int(
                        i64::try_from(START_BOUND.as_secs()).unwrap()
                    )),
                )
            );
        }

        #[tokio::test(start_paused = true)]
        async fn disable_during_hung_start_applies_after_bound() {
            let (_never_released, hold) = oneshot::channel();
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    hold_start: Some(hold),
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            let enabling = tokio::spawn({
                let slot = slot.clone();
                async move { slot.set_enabled(true).await }
            });
            assert!(
                settle_tasks(|| factory.starts() == 1).await,
                "start never began"
            );

            let state = slot.set_enabled(false).await.unwrap();

            assert_eq!(state, LifecycleState::Disabled);
            enabling.await.unwrap().unwrap();
        }
    }

    mod failed_start {
        use super::*;

        #[tokio::test]
        async fn keeps_gate_closed() {
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    fail_once: Some(token_rejected()),
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);

            let failed = harness.slot(&factory).set_enabled(true).await.unwrap();

            assert_eq!(failed, LifecycleState::Failed(token_rejected()));
            assert!(harness.gate.is_disabled(&factory.id));
        }

        #[tokio::test]
        async fn is_retried_by_later_enable() {
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    fail_once: Some(token_rejected()),
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();

            let retried = slot.set_enabled(true).await.unwrap();

            assert_eq!(retried, LifecycleState::Running);
            assert_eq!(factory.starts(), 2);
            assert!(!harness.gate.is_disabled(&factory.id));
        }
    }

    mod activate {
        use super::*;

        #[tokio::test]
        async fn rebuilds_running_integration_returning_new_object() {
            let factory = FakeFactory::new(
                "discord",
                Behaviour {
                    installs_object: true,
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            slot.set_enabled(true).await.unwrap();

            let object = slot.activate().await.unwrap();

            assert_eq!(object.generation, 2);
            assert_eq!((factory.starts(), factory.teardowns()), (2, 1));
            assert!(settle_tasks(|| factory.live_tasks() == 1).await);
        }

        #[tokio::test]
        async fn errors_when_start_installs_no_object() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let harness = Harness::launch(&factory);

            let result = harness.slot(&factory).activate().await;

            assert!(result.is_err());
            assert_eq!(
                harness.supervisor.state_of(&factory.id),
                LifecycleState::Running
            );
        }

        #[tokio::test]
        async fn returns_start_failure_reason() {
            let factory = FakeFactory::new(
                "discord",
                Behaviour {
                    fail_once: Some(token_rejected()),
                    installs_object: true,
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);

            let result = harness.slot(&factory).activate().await;

            assert_eq!(result, Err(token_rejected()));
        }
    }

    mod shutdown {
        use super::*;

        #[tokio::test]
        async fn keeps_stored_enabled_choice() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let harness = Harness::launch(&factory);
            harness.slot(&factory).set_enabled(true).await.unwrap();

            harness.supervisor.shutdown(AMPLE_SHUTDOWN_BUDGET).await;

            assert_eq!(
                stored_value(&harness.settings, &factory.id).as_deref(),
                Some("true")
            );
        }

        #[tokio::test]
        async fn second_call_runs_no_teardown() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let harness = Harness::launch(&factory);
            harness.slot(&factory).set_enabled(true).await.unwrap();

            harness.supervisor.shutdown(AMPLE_SHUTDOWN_BUDGET).await;
            harness.supervisor.shutdown(AMPLE_SHUTDOWN_BUDGET).await;

            assert_eq!(factory.teardowns(), 1);
        }

        #[test]
        fn returns_at_budget_naming_slot_still_stopping() {
            let hung = FakeFactory::new(
                "twitch",
                Behaviour {
                    teardown_hangs: true,
                    ..Behaviour::default()
                },
            );
            let clean = FakeFactory::new("kick", Behaviour::default());
            let runtime = paused_runtime();

            let (_, lines) = forge_test_support::log_capture::capture(tracing::Level::WARN, || {
                runtime.block_on(async {
                    let harness = launch_all(&[&hung, &clean]);
                    harness.slot(&hung).set_enabled(true).await.unwrap();
                    harness.slot(&clean).set_enabled(true).await.unwrap();
                    let began = tokio::time::Instant::now();

                    harness.supervisor.shutdown(SHUTDOWN_BUDGET).await;

                    assert_eq!(began.elapsed(), SHUTDOWN_BUDGET);
                    assert_eq!(
                        harness.supervisor.state_of(&hung.id),
                        LifecycleState::Stopping
                    );
                });
            });

            let overruns = overrun_lines(&lines);
            assert!(
                matches!(
                    overruns.as_slice(),
                    [unfinished] if unfinished.contains("twitch") && !unfinished.contains("kick")
                ),
                "got {overruns:?}"
            );
        }

        #[test]
        fn logs_no_overrun_within_budget() {
            let factory = FakeFactory::new("twitch", Behaviour::default());
            let runtime = paused_runtime();

            let (_, lines) = forge_test_support::log_capture::capture(tracing::Level::WARN, || {
                runtime.block_on(async {
                    let harness = Harness::launch(&factory);
                    harness.slot(&factory).set_enabled(true).await.unwrap();

                    harness.supervisor.shutdown(SHUTDOWN_BUDGET).await;
                });
            });

            assert!(overrun_lines(&lines).is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn outliving_teardown_settles_at_own_bound() {
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    teardown_hangs: true,
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            harness.slot(&factory).set_enabled(true).await.unwrap();
            let mut states = harness.supervisor.watch();
            harness.supervisor.shutdown(SHUTDOWN_BUDGET).await;

            tokio::time::timeout(FAKE_GRACE * 4, async {
                while states.current().get(&factory.id) != Some(&LifecycleState::Disabled) {
                    states.changed().await;
                }
            })
            .await
            .expect("the teardown bound must settle the slot after shutdown gave up waiting");

            assert_eq!(factory.live_teardowns(), 0);
        }

        #[tokio::test(start_paused = true)]
        async fn tears_down_in_flight_start_once_up() {
            let (release, hold) = oneshot::channel();
            let factory = FakeFactory::new(
                "twitch",
                Behaviour {
                    hold_start: Some(hold),
                    ..Behaviour::default()
                },
            );
            let harness = Harness::launch(&factory);
            let slot = harness.slot(&factory);
            let enabling = tokio::spawn(async move { slot.set_enabled(true).await });
            assert!(
                settle_tasks(|| factory.starts() == 1).await,
                "start never began"
            );
            let mut states = harness.supervisor.watch();

            harness.supervisor.shutdown(SHUTDOWN_BUDGET).await;
            release.send(()).unwrap();
            enabling.await.unwrap().unwrap();

            while states.current().get(&factory.id) != Some(&LifecycleState::Disabled) {
                states.changed().await;
            }
            assert_eq!(factory.teardowns(), 1);
        }

        #[tokio::test]
        async fn retires_every_running_slot() {
            let (first, second) = (installing("twitch"), installing("kick"));
            let harness = launch_all(&[&first, &second]);
            for factory in [&first, &second] {
                harness.slot(factory).set_enabled(true).await.unwrap();
            }

            harness.supervisor.shutdown(AMPLE_SHUTDOWN_BUDGET).await;

            for factory in [&first, &second] {
                assert_eq!(
                    harness.supervisor.state_of(&factory.id),
                    LifecycleState::Disabled
                );
                assert_eq!(factory.finished_teardowns(), 1);
                assert!(harness.gate.is_disabled(&factory.id));
                assert!(harness.objects.get(&factory.id).is_none());
            }
        }

        #[tokio::test]
        async fn runs_no_teardown_for_stopped_slot() {
            let (running, idle) = (installing("twitch"), installing("obs"));
            let harness = launch_all(&[&running, &idle]);
            harness.slot(&running).set_enabled(true).await.unwrap();

            harness.supervisor.shutdown(AMPLE_SHUTDOWN_BUDGET).await;

            assert_eq!(idle.teardowns(), 0);
        }
    }
}
