#![expect(clippy::unwrap_used, reason = "test fixtures")]
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{
    ActionCancelRegistry, ActionEngineHandle, Catalog, ExecutionRequest, QuickActionOrigin,
    spawn_action_engine,
};
use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRegistry, SubActionRunner,
};
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::{
    ActionRepo, ActionStats, ActionTelemetry, CatalogRevision, ExecutionStatus, HistoryRepo,
    StorageError,
};
use forge_types::{
    Action, ActionId, ArgStack, EventId, ExecutionContext, ExecutionOutcome, IntegrationId,
    QueueId, SubActionConfig, SubActionOutcome, SubActionStep, SubActionTelemetry, VerbatimText,
};
use time::OffsetDateTime;
use tokio::sync::{Notify, watch};

const FAIL_KIND_ID: &str = "test.fail";
const GATE_KIND_ID: &str = "test.gate";
const OWNED_KIND_ID: &str = "test.owned";
const FAILED_RUN_DURATION_MS: u64 = 42;

const HANG_GUARD: Duration = Duration::from_secs(30);

struct WriteSignal(watch::Sender<u64>);

impl WriteSignal {
    fn new() -> Self {
        Self(watch::Sender::new(0))
    }

    fn bump(&self) {
        self.0.send_modify(|writes| *writes += 1);
    }

    async fn until<F: Fn() -> bool>(&self, holds: F) -> bool {
        let mut writes = self.0.subscribe();
        tokio::time::timeout(HANG_GUARD, async {
            while !holds() {
                writes.changed().await.unwrap();
            }
        })
        .await
        .is_ok()
    }
}

struct SpyActionRepo {
    actions: Mutex<HashMap<ActionId, Action>>,
    records: Mutex<Vec<(ActionId, u64, ExecutionStatus)>>,
    fail_record: bool,
    written: WriteSignal,
}

impl SpyActionRepo {
    fn new() -> Self {
        Self {
            actions: Mutex::new(HashMap::new()),
            records: Mutex::new(Vec::new()),
            fail_record: false,
            written: WriteSignal::new(),
        }
    }

    fn failing_record() -> Self {
        Self {
            fail_record: true,
            ..Self::new()
        }
    }

    fn seed(&self, action: Action) {
        self.actions.lock().unwrap().insert(action.id, action);
    }

    fn records(&self) -> Vec<(ActionId, u64, ExecutionStatus)> {
        self.records.lock().unwrap().clone()
    }
}

impl SpyActionRepo {
    async fn record_one(
        &self,
        action_id: ActionId,
        _started_at: OffsetDateTime,
        duration_ms: u64,
        status: ExecutionStatus,
    ) -> Result<(), StorageError> {
        self.records
            .lock()
            .unwrap()
            .push((action_id, duration_ms, status));
        self.written.bump();
        if self.fail_record {
            return Err(StorageError::Connection {
                reason: "forced record_execution failure".to_owned(),
            });
        }
        Ok(())
    }
}

#[async_trait]
impl ActionRepo for SpyActionRepo {
    async fn list(&self) -> Result<Vec<Action>, StorageError> {
        Ok(self.actions.lock().unwrap().values().cloned().collect())
    }
    async fn get(&self, id: ActionId) -> Result<Option<Action>, StorageError> {
        Ok(self.actions.lock().unwrap().get(&id).cloned())
    }
    async fn save(&self, _action: &Action) -> Result<(), StorageError> {
        Ok(())
    }
    async fn telemetry(&self, _id: ActionId) -> Result<ActionTelemetry, StorageError> {
        Ok(ActionTelemetry::default())
    }
    async fn prune_executions_before(
        &self,
        _cutoff: OffsetDateTime,
        _chunk_rows: u32,
    ) -> Result<u64, StorageError> {
        Ok(0)
    }

    async fn count(&self) -> Result<usize, forge_storage::StorageError> {
        Ok(forge_storage::ActionRepo::list(self).await?.len())
    }

    async fn ids_named(
        &self,
        name: &str,
    ) -> Result<Vec<forge_types::ActionId>, forge_storage::StorageError> {
        Ok(forge_storage::ActionRepo::list(self)
            .await?
            .into_iter()
            .filter(|action| action.name == name)
            .map(|action| action.id)
            .collect())
    }

    async fn record_executions(
        &self,
        executions: &[forge_storage::ActionExecution],
    ) -> Result<(), forge_storage::StorageError> {
        for execution in executions {
            self.record_one(
                execution.action_id,
                execution.started_at,
                execution.duration_ms,
                execution.status,
            )
            .await?;
        }
        Ok(())
    }

    async fn set_enabled(
        &self,
        _id: forge_types::ActionId,
        _enabled: bool,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn toggle_enabled(
        &self,
        _id: forge_types::ActionId,
    ) -> Result<Option<bool>, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn duplicate(
        &self,
        _source_id: forge_types::ActionId,
        _new_id: forge_types::ActionId,
        _new_name: &str,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn archive_reporting_cancelled_runs(
        &self,
        _id: forge_types::ActionId,
    ) -> Result<Option<u64>, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn restore(
        &self,
        _id: forge_types::ActionId,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn list_archived(&self) -> Result<Vec<forge_types::Action>, forge_storage::StorageError> {
        Ok(Vec::new())
    }
}

struct SpyHistoryRepo {
    saved: Mutex<Vec<(ActionId, ExecutionOutcome)>>,
    written: WriteSignal,
}

impl SpyHistoryRepo {
    fn new() -> Self {
        Self {
            saved: Mutex::new(Vec::new()),
            written: WriteSignal::new(),
        }
    }

    fn saved(&self) -> Vec<(ActionId, ExecutionOutcome)> {
        self.saved.lock().unwrap().clone()
    }
}

impl SpyHistoryRepo {
    async fn save_one(&self, ctx: &ExecutionContext) -> Result<(), StorageError> {
        self.saved
            .lock()
            .unwrap()
            .push((ctx.action_id, ctx.outcome.clone()));
        self.written.bump();
        Ok(())
    }
}

#[async_trait]
impl HistoryRepo for SpyHistoryRepo {
    async fn recent_for_action(
        &self,
        _action_id: ActionId,
        _limit: u32,
    ) -> Result<Vec<ExecutionContext>, StorageError> {
        Ok(vec![])
    }
    async fn recent_for_builtin(
        &self,
        _builtin_id: &str,
        _limit: u32,
    ) -> Result<Vec<ExecutionContext>, StorageError> {
        Ok(vec![])
    }
    async fn stats_summary(
        &self,
        _since: OffsetDateTime,
    ) -> Result<HashMap<ActionId, ActionStats>, StorageError> {
        Ok(HashMap::new())
    }

    async fn save_batch(
        &self,
        contexts: &[forge_types::ExecutionContext],
    ) -> Result<(), forge_storage::StorageError> {
        for ctx in contexts {
            self.save_one(ctx).await?;
        }
        Ok(())
    }

    async fn recent(
        &self,
        _limit: u32,
    ) -> Result<Vec<forge_types::ExecutionContext>, forge_storage::StorageError> {
        Ok(Vec::new())
    }
}

enum Behavior {
    FailAfterRecordedDuration,
    UntilCancelled(Arc<Notify>),
    Count(Arc<AtomicUsize>),
}

struct ScriptedRunner {
    id: &'static str,
    behavior: Behavior,
}

impl StepCatalogEntry for ScriptedRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        self.id
    }
    fn summary(&self) -> &str {
        ""
    }
    fn search_text(&self) -> &str {
        ""
    }
    fn icon_name(&self) -> &str {
        ""
    }
}

#[async_trait]
impl SubActionRunner for ScriptedRunner {
    fn id(&self) -> &str {
        self.id
    }
    fn default_config(&self) -> SubActionConfig {
        SubActionConfig::new()
    }
    fn config_fields(&self) -> Vec<FormField> {
        Vec::new()
    }
    fn validate_config(&self, _: &SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }
    async fn execute(
        &self,
        _: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id);
        match &self.behavior {
            Behavior::FailAfterRecordedDuration => {
                let failed = timer.failed(VerbatimText::new("boom").into());
                (
                    SubActionTelemetry {
                        duration_ms: FAILED_RUN_DURATION_MS,
                        ..failed
                    },
                    None,
                )
            }
            Behavior::UntilCancelled(running) => {
                running.notify_one();
                ctx.cancel.cancelled().await;
                (timer.success(), None)
            }
            Behavior::Count(runs) => {
                runs.fetch_add(1, Ordering::SeqCst);
                (timer.success(), None)
            }
        }
    }
}

fn runner(id: &'static str, behavior: Behavior) -> Box<dyn SubActionRunner> {
    Box::new(ScriptedRunner { id, behavior })
}

fn action_with(steps: &[&str]) -> Action {
    forge_test_support::sequential_action(
        ActionId::new(),
        "target",
        QueueId::new(),
        steps.iter().map(|kind_id| step(kind_id)).collect(),
    )
}

fn step(kind_id: &str) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config: SubActionConfig::new(),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn request(action_id: ActionId) -> ExecutionRequest {
    ExecutionRequest {
        action_id,
        trigger_event_id: EventId::new(),
        trigger_kind: None,
        manual_test: false,
        initial_args: ArgStack::new(),
    }
}

fn twitch() -> IntegrationId {
    IntegrationId::from_static("twitch")
}

struct Rig {
    repo: Arc<SpyActionRepo>,
    history: Arc<SpyHistoryRepo>,
    cancel: Arc<ActionCancelRegistry>,
    engine: ActionEngineHandle,
}

fn rig_over(repo: SpyActionRepo, registry: SubActionRegistry) -> Rig {
    let repo = Arc::new(repo);
    let history = Arc::new(SpyHistoryRepo::new());
    let cancel = Arc::new(ActionCancelRegistry::new());
    let mut instances = MockTriggerInstanceRepo::new();
    instances.expect_list_for_action().returning(|_| Ok(vec![]));
    instances
        .expect_instances_by_action()
        .returning(|| Ok(Default::default()));
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        catalog: Catalog::new(repo.clone(), Arc::new(instances), CatalogRevision::new()),
        actions: repo.clone(),
        history: history.clone(),
        sub_action_registry: Arc::new(registry),
        cancel_registry: Arc::clone(&cancel),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    Rig {
        repo,
        history,
        cancel,
        engine,
    }
}

fn rig(registry: SubActionRegistry) -> Rig {
    rig_over(SpyActionRepo::new(), registry)
}

impl Rig {
    fn seeded(&self, steps: &[&str]) -> ActionId {
        let action = action_with(steps);
        let id = action.id;
        self.repo.seed(action);
        id
    }

    async fn until_recorded(&self, rows: usize) {
        assert!(
            self.repo
                .written
                .until(|| self.repo.records().len() == rows)
                .await,
            "the engine never recorded {rows} telemetry rows",
        );
    }

    async fn until_saved(&self, id: ActionId, outcome: &ExecutionOutcome) {
        assert!(
            self.history
                .written
                .until(|| self
                    .history
                    .saved()
                    .iter()
                    .any(|(saved, o)| *saved == id && o == outcome))
                .await,
            "the run was never saved to history as {outcome:?}",
        );
    }
}

mod telemetry_row {
    use super::*;

    #[tokio::test]
    async fn records_success_for_completed_run() {
        let rig = rig(SubActionRegistry::new());
        let id = rig.seeded(&[]);

        rig.engine.dispatch(request(id)).await.unwrap();

        rig.until_recorded(1).await;
        assert_eq!(rig.repo.records(), vec![(id, 0, ExecutionStatus::Success)]);
    }

    #[tokio::test]
    async fn records_error_with_run_duration_for_failed_run() {
        let mut registry = SubActionRegistry::new();
        registry
            .register(runner(FAIL_KIND_ID, Behavior::FailAfterRecordedDuration))
            .unwrap();
        let rig = rig(registry);
        let id = rig.seeded(&[FAIL_KIND_ID]);

        rig.engine.dispatch(request(id)).await.unwrap();

        rig.until_recorded(1).await;
        assert_eq!(
            rig.repo.records(),
            vec![(id, FAILED_RUN_DURATION_MS, ExecutionStatus::Error)]
        );
    }

    #[tokio::test]
    async fn is_not_recorded_for_cancelled_run() {
        let running = Arc::new(Notify::new());
        let mut registry = SubActionRegistry::new();
        registry
            .register(runner(
                GATE_KIND_ID,
                Behavior::UntilCancelled(Arc::clone(&running)),
            ))
            .unwrap();
        let rig = rig(registry);
        let id = rig.seeded(&[GATE_KIND_ID]);
        rig.engine.dispatch(request(id)).await.unwrap();
        tokio::time::timeout(HANG_GUARD, running.notified())
            .await
            .expect("the gated step never started");

        rig.cancel.cancel(id);

        rig.until_saved(id, &ExecutionOutcome::Cancelled).await;
        assert_eq!(rig.repo.records(), Vec::new());
    }

    #[tokio::test]
    async fn failed_write_does_not_stop_later_runs_recording() {
        let rig = rig_over(SpyActionRepo::failing_record(), SubActionRegistry::new());
        let id = rig.seeded(&[]);
        rig.engine.dispatch(request(id)).await.unwrap();
        rig.until_recorded(1).await;

        rig.engine.dispatch(request(id)).await.unwrap();

        rig.until_recorded(2).await;
    }
}

mod cancel_guard {
    use super::*;

    #[tokio::test]
    async fn deregisters_after_run_completes() {
        let rig = rig(SubActionRegistry::new());
        let id = rig.seeded(&[]);
        rig.engine.dispatch(request(id)).await.unwrap();
        rig.until_saved(id, &ExecutionOutcome::Success).await;

        let deregistered = tokio::time::timeout(HANG_GUARD, async {
            while rig.cancel.cancel(id) != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await;

        assert!(
            deregistered.is_ok(),
            "the guard must have deregistered the finished run"
        );
    }
}

mod quick_action {
    use super::*;

    #[tokio::test]
    async fn of_disabled_integration_reports_integration_disabled() {
        let runs = Arc::new(AtomicUsize::new(0));
        let mut registry = SubActionRegistry::new();
        registry
            .owned_by(twitch())
            .register(runner(OWNED_KIND_ID, Behavior::Count(Arc::clone(&runs))))
            .unwrap();
        let rig = rig(registry);
        rig.engine.integration_gate().disable(twitch());

        let outcome = rig
            .engine
            .execute_quick_action(
                step(OWNED_KIND_ID),
                QuickActionOrigin {
                    builtin_id: "twitch".to_owned(),
                    label: "Quick".to_owned(),
                },
                None,
            )
            .await
            .unwrap()
            .outcome()
            .await
            .unwrap();

        assert_eq!(
            (outcome, runs.load(Ordering::SeqCst)),
            (SubActionOutcome::IntegrationDisabled(twitch()), 0)
        );
    }
}
