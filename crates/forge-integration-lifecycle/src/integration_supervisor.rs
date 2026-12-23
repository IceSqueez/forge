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
