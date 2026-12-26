#![expect(clippy::unwrap_used, reason = "test fixtures")]
use forge_events::test_support::CapturingPublisher;
use forge_storage::DataProvider;
mod common;
use common::runners::GateRunner;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::ScriptCatalog;
use forge_engine::{ActionCancelRegistry, Catalog, ExecutionRequest, spawn_action_engine};
use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, SubActionCategory, SubActionRegistry,
    SubActionRunner,
};
use forge_steps::{ChatSendMessageRunner, ScriptRunInlineRunner};
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::{
    ActionRepo, ActionStats, ActionTelemetry, CatalogRevision, ExecutionStatus, HistoryRepo,
    StorageError,
};
use forge_types::{
    Action, ActionId, ArgStack, EventId, ExecutionContext, ExecutionOutcome, IntegrationId,
    QueueId, SubActionConfig, SubActionOutcome, SubActionStep, SubActionTelemetry, Variant,
    integration_disabled_message,
};
use time::OffsetDateTime;
use tokio::sync::{Notify, watch};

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

struct FailRunner;

impl StepCatalogEntry for FailRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        ""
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
impl SubActionRunner for FailRunner {
    fn id(&self) -> &str {
        "test.fail"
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
        (
            SubActionTelemetry {
                args_in: ::std::collections::BTreeMap::new(),
                produced: ::std::collections::BTreeMap::new(),
                position: forge_types::StepPosition::TopLevel(ctx.index),
                kind: "test.fail".to_owned(),
                started_at: OffsetDateTime::now_utc(),
                duration_ms: 42,
                outcome: SubActionOutcome::Failed(forge_types::VerbatimText::new("boom").into()),
            },
            None,
        )
    }
}

fn action_with(steps: Vec<&str>) -> Action {
    forge_test_support::sequential_action(
        ActionId::new(),
        "target",
        QueueId::new(),
        steps
            .into_iter()
            .map(|k| SubActionStep {
                kind_id: k.to_owned(),
                config: SubActionConfig::new(),
                enabled: true,
                continue_on_error: false,
                condition: None,
                label: None,
            })
            .collect(),
    )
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

fn catalog_over(repo: &Arc<SpyActionRepo>) -> Arc<Catalog> {
    let mut instances = MockTriggerInstanceRepo::new();
    instances.expect_list_for_action().returning(|_| Ok(vec![]));
    instances
        .expect_instances_by_action()
        .returning(|| Ok(Default::default()));
    Catalog::new(repo.clone(), Arc::new(instances), CatalogRevision::new())
}

const ENGINE_DRAIN_GRACE: std::time::Duration = std::time::Duration::from_secs(30);

#[tokio::test]
async fn successful_execution_records_one_success_row() {
    let repo = Arc::new(SpyActionRepo::new());
    let action = action_with(vec![]);
    let id = action.id;
    repo.seed(action);

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: catalog_over(&repo),
        actions: repo.clone(),
        history: Arc::new(SpyHistoryRepo::new()),
        sub_action_registry: Arc::new(SubActionRegistry::new()),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    engine.dispatch(request(id)).await.unwrap();

    assert!(
        repo.written.until(|| repo.records().len() == 1).await,
        "a completed run must record exactly one telemetry row",
    );
    engine.stopped(ENGINE_DRAIN_GRACE).await;
    let records = repo.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].0, id);
    assert_eq!(records[0].2, ExecutionStatus::Success);
}

#[tokio::test]
async fn failed_execution_records_one_error_row() {
    let repo = Arc::new(SpyActionRepo::new());
    let action = action_with(vec!["test.fail"]);
    let id = action.id;
    repo.seed(action);

    let mut reg = SubActionRegistry::new();
    reg.register(Box::new(FailRunner)).unwrap();

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: catalog_over(&repo),
        actions: repo.clone(),
        history: Arc::new(SpyHistoryRepo::new()),
        sub_action_registry: Arc::new(reg),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    engine.dispatch(request(id)).await.unwrap();

    assert!(
        repo.written.until(|| repo.records().len() == 1).await,
        "a failed run must record exactly one telemetry row",
    );
    engine.stopped(ENGINE_DRAIN_GRACE).await;
    let records = repo.records();
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].2,
        ExecutionStatus::Error,
        "a failed outcome maps to ExecutionStatus::Error",
    );
    assert_eq!(
        records[0].1, 42,
        "the recorded duration is the run's real total"
    );
}

#[tokio::test]
async fn cancelled_execution_records_no_row_but_saves_history() {
    let repo = Arc::new(SpyActionRepo::new());
    let action = action_with(vec!["test.gate"]);
    let id = action.id;
    repo.seed(action);

    let running = Arc::new(Notify::new());
    let mut reg = SubActionRegistry::new();
    reg.register(Box::new(GateRunner {
        running: Arc::clone(&running),
    }))
    .unwrap();

    let history = Arc::new(SpyHistoryRepo::new());
    let cancel_registry = Arc::new(ActionCancelRegistry::new());
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: catalog_over(&repo),
        actions: repo.clone(),
        history: history.clone(),
        sub_action_registry: Arc::new(reg),
        cancel_registry: Arc::clone(&cancel_registry),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    engine.dispatch(request(id)).await.unwrap();

    tokio::time::timeout(Duration::from_secs(30), running.notified())
        .await
        .expect("gated action never reached its in-flight point");
    cancel_registry.cancel(id);

    assert!(
        history
            .written
            .until(|| history
                .saved()
                .iter()
                .any(|(a, o)| *a == id && matches!(o, ExecutionOutcome::Cancelled)))
            .await,
        "a cancelled run must still be saved to history",
    );
    assert!(
        repo.records().is_empty(),
        "a cancelled run must NOT record a telemetry row, got {:?}",
        repo.records(),
    );
}

#[tokio::test]
async fn a_failed_telemetry_write_does_not_stop_later_runs_from_recording() {
    let repo = Arc::new(SpyActionRepo::failing_record());
    let action = action_with(vec![]);
    let id = action.id;
    repo.seed(action);

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: catalog_over(&repo),
        actions: repo.clone(),
        history: Arc::new(SpyHistoryRepo::new()),
        sub_action_registry: Arc::new(SubActionRegistry::new()),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });

    engine.dispatch(request(id)).await.unwrap();
    assert!(
        repo.written.until(|| repo.records().len() == 1).await,
        "the first run never reached its telemetry write",
    );
    engine.dispatch(request(id)).await.unwrap();

    assert!(
        repo.written.until(|| repo.records().len() == 2).await,
        "a later run must still record telemetry after a failed write",
    );
}

struct OkRunner {
    runs: Arc<std::sync::atomic::AtomicUsize>,
}

impl StepCatalogEntry for OkRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        ""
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
impl SubActionRunner for OkRunner {
    fn id(&self) -> &str {
        "test.owned"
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
        self.runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        (
            forge_registry::StepTimer::start(ctx, "test.owned").success(),
            None,
        )
    }
}

fn twitch() -> IntegrationId {
    IntegrationId::from_static("twitch")
}

fn disabled_twitch_reason() -> ExecutionOutcome {
    ExecutionOutcome::Failed(integration_disabled_message(&twitch()).into())
}

fn spawn_with(
    repo: &Arc<SpyActionRepo>,
    history: &Arc<SpyHistoryRepo>,
    reg: SubActionRegistry,
) -> forge_engine::ActionEngineHandle {
    spawn_action_engine(forge_engine::ActionEngineParts {
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        catalog: catalog_over(repo),
        actions: repo.clone(),
        history: history.clone(),
        sub_action_registry: Arc::new(reg),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    })
}

#[tokio::test]
async fn a_run_reaching_a_disabled_integration_step_is_recorded_as_a_failure_naming_it() {
    let repo = Arc::new(SpyActionRepo::new());
    let action = action_with(vec!["test.owned"]);
    let id = action.id;
    repo.seed(action);
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut reg = SubActionRegistry::new();
    reg.owned_by(twitch())
        .register(Box::new(OkRunner {
            runs: Arc::clone(&runs),
        }))
        .unwrap();
    let history = Arc::new(SpyHistoryRepo::new());
    let engine = spawn_with(&repo, &history, reg);
    engine.integration_gate().disable(twitch());

    engine.dispatch(request(id)).await.unwrap();

    assert!(
        history.written.until(|| !history.saved().is_empty()).await,
        "the run was never saved to history",
    );
    assert_eq!(history.saved()[0].1, disabled_twitch_reason());
    assert!(repo.written.until(|| repo.records().len() == 1).await);
    assert_eq!(repo.records()[0].2, ExecutionStatus::Error);
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn disabling_an_integration_mid_run_fails_the_run_instead_of_cancelling_it() {
    let repo = Arc::new(SpyActionRepo::new());
    let action = action_with(vec!["test.gate"]);
    let id = action.id;
    repo.seed(action);
    let running = Arc::new(Notify::new());
    let mut reg = SubActionRegistry::new();
    reg.owned_by(twitch())
        .register(Box::new(GateRunner {
            running: Arc::clone(&running),
        }))
        .unwrap();
    let history = Arc::new(SpyHistoryRepo::new());
    let engine = spawn_with(&repo, &history, reg);

    engine.dispatch(request(id)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), running.notified())
        .await
        .expect("the owned step never started");
    assert_eq!(engine.integration_gate().disable(twitch()), 1);

    assert!(
        history.written.until(|| !history.saved().is_empty()).await,
        "the run was never saved to history",
    );
    assert_eq!(history.saved()[0].1, disabled_twitch_reason());
}

#[tokio::test]
async fn a_quick_action_of_a_disabled_integration_reports_integration_disabled() {
    let repo = Arc::new(SpyActionRepo::new());
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut reg = SubActionRegistry::new();
    reg.owned_by(twitch())
        .register(Box::new(OkRunner {
            runs: Arc::clone(&runs),
        }))
        .unwrap();
    let engine = spawn_with(&repo, &Arc::new(SpyHistoryRepo::new()), reg);
    engine.integration_gate().disable(twitch());

    let outcome = engine
        .execute_quick_action(
            action_with(vec!["test.owned"]).sub_actions.remove(0),
            forge_engine::QuickActionOrigin {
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

    assert_eq!(outcome, SubActionOutcome::IntegrationDisabled(twitch()));
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_chat_send_targeted_at_a_disabled_platform_fails_the_run_visibly() {
    let repo = Arc::new(SpyActionRepo::new());
    let mut action = action_with(vec!["twitch.chat.send_message"]);
    action.sub_actions[0].config = SubActionConfig::from([
        ("message".to_owned(), Variant::String("hello".to_owned())),
        ("target".to_owned(), Variant::String("twitch".to_owned())),
    ]);
    let id = action.id;
    repo.seed(action);
    let mut reg = SubActionRegistry::new();
    reg.register(Box::new(ChatSendMessageRunner)).unwrap();
    let history = Arc::new(SpyHistoryRepo::new());
    let engine = spawn_with(&repo, &history, reg);
    engine.integration_gate().disable(twitch());

    engine.dispatch(request(id)).await.unwrap();

    assert!(
        history.written.until(|| !history.saved().is_empty()).await,
        "the run was never saved to history",
    );
    assert!(
        history.saved()[0].1
            == ExecutionOutcome::Failed(integration_disabled_message(&twitch()).into()),
        "a send targeted at a disabled platform must fail naming it, got {:?}",
        history.saved()[0].1,
    );
}

#[tokio::test]
async fn a_quick_chat_send_targeted_at_a_disabled_platform_reports_integration_disabled() {
    let repo = Arc::new(SpyActionRepo::new());
    let mut reg = SubActionRegistry::new();
    reg.register(Box::new(ChatSendMessageRunner)).unwrap();
    let engine = spawn_with(&repo, &Arc::new(SpyHistoryRepo::new()), reg);
    let kick = IntegrationId::from_static("kick");
    engine.integration_gate().disable(kick.clone());
    let mut step = action_with(vec!["twitch.chat.send_message"])
        .sub_actions
        .remove(0);
    step.config = SubActionConfig::from([
        ("message".to_owned(), Variant::String("hello".to_owned())),
        ("target".to_owned(), Variant::String("kick".to_owned())),
    ]);

    let outcome = engine
        .execute_quick_action(
            step,
            forge_engine::QuickActionOrigin {
                builtin_id: "kick".to_owned(),
                label: "Quick".to_owned(),
            },
            None,
        )
        .await
        .unwrap()
        .outcome()
        .await
        .unwrap();

    assert_eq!(outcome, SubActionOutcome::IntegrationDisabled(kick));
}

struct ScriptHarness {
    engine: forge_engine::ActionEngineHandle,
    history: Arc<SpyHistoryRepo>,
    published: Arc<CapturingPublisher>,
    _backend: Arc<forge_storage_sqlite::SqliteBackend>,
    _media: tempfile::TempDir,
}

impl ScriptHarness {
    async fn new(repo: &Arc<SpyActionRepo>) -> Self {
        let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
            .await
            .into_parts();
        let backend = Arc::new(backend);
        forge_storage::write_setting(
            backend.settings_repo().as_ref(),
            &forge_script::settings::TIMEOUT_MS,
            &10_000,
        )
        .await
        .unwrap();
        let published = CapturingPublisher::shared();
        let mut reg = SubActionRegistry::new();
        reg.register(Box::new(ScriptRunInlineRunner::new(
            Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default())),
            backend.globals_repo() as Arc<dyn forge_storage::GlobalsRepo>,
            Arc::clone(&published) as Arc<dyn forge_events::EventPublisher>,
            backend.settings_repo() as Arc<dyn forge_storage::SettingsRepo>,
        )))
        .unwrap();
        let history = Arc::new(SpyHistoryRepo::new());
        let engine = spawn_with(repo, &history, reg);
        Self {
            engine,
            history,
            published,
            _backend: backend,
            _media: media,
        }
    }

    fn chat_sends(&self) -> usize {
        self.published.count_kind("chat.send.request")
    }

    async fn run_quick(&self, body: &str) -> SubActionOutcome {
        self.engine
            .execute_quick_action(
                inline_script_step(body),
                forge_engine::QuickActionOrigin {
                    builtin_id: "twitch".to_owned(),
                    label: "Quick".to_owned(),
                },
                None,
            )
            .await
            .unwrap()
            .outcome()
            .await
            .unwrap()
    }
}

const SEND_TO_TWITCH: &str = r#"forge::chat::send("twitch", "hello")"#;

fn inline_script_step(body: &str) -> SubActionStep {
    let mut step = action_with(vec!["script.run.inline"]).sub_actions.remove(0);
    step.config = SubActionConfig::from([("body".to_owned(), Variant::String(body.to_owned()))]);
    step
}

fn names_disabled_twitch(reason: &forge_types::UserText) -> bool {
    let forge_types::UserText::Message(message) = reason else {
        return false;
    };
    message.code().to_string() == "core.inline_script_failed"
        && message.detail().is_some_and(|detail| {
            detail.as_str().contains(&format!(
                "{} (integration=twitch)",
                forge_types::INTEGRATION_DISABLED
            ))
        })
}

#[tokio::test]
async fn a_quick_script_sending_to_a_disabled_integration_fails_naming_it_and_sends_nothing() {
    let harness = ScriptHarness::new(&Arc::new(SpyActionRepo::new())).await;
    harness.engine.integration_gate().disable(twitch());

    let outcome = harness.run_quick(SEND_TO_TWITCH).await;

    assert!(
        matches!(&outcome, SubActionOutcome::Failed(reason) if names_disabled_twitch(reason)),
        "the quick script must fail naming the disabled integration, got {outcome:?}"
    );
    assert_eq!(harness.chat_sends(), 0);
}

#[tokio::test]
async fn re_enabling_an_integration_lets_the_next_quick_script_send_through() {
    let harness = ScriptHarness::new(&Arc::new(SpyActionRepo::new())).await;
    harness.engine.integration_gate().disable(twitch());
    let blocked = harness.run_quick(SEND_TO_TWITCH).await;

    harness.engine.integration_gate().enable(&twitch());
    let admitted = harness.run_quick(SEND_TO_TWITCH).await;

    assert!(blocked.is_failure(), "got {blocked:?}");
    assert_eq!(admitted, SubActionOutcome::Success);
    assert_eq!(harness.chat_sends(), 1);
}

#[tokio::test]
async fn an_action_script_sending_to_a_disabled_integration_fails_the_run_and_sends_nothing() {
    let repo = Arc::new(SpyActionRepo::new());
    let mut action = action_with(vec!["script.run.inline"]);
    action.sub_actions[0] = inline_script_step(SEND_TO_TWITCH);
    let id = action.id;
    repo.seed(action);
    let harness = ScriptHarness::new(&repo).await;
    harness.engine.integration_gate().disable(twitch());

    harness.engine.dispatch(request(id)).await.unwrap();

    assert!(
        harness
            .history
            .written
            .until(|| !harness.history.saved().is_empty())
            .await,
        "the run was never saved to history",
    );
    assert!(
        matches!(&harness.history.saved()[0].1, ExecutionOutcome::Failed(reason) if names_disabled_twitch(reason)),
        "the run must fail naming the disabled integration, got {:?}",
        harness.history.saved()[0].1,
    );
    assert_eq!(harness.chat_sends(), 0);
}
