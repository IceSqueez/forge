#![expect(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use forge_components::Toasts;
use forge_engine::{ActionCancelRegistry, Catalog, QueueScheduler, spawn_action_engine};
use forge_registry::{RunContext, StepTimer, SubActionRegistry};
use forge_storage::DataProvider;
use forge_types::{Action, SubActionConfig, SubActionTelemetry};
use gpui::{App, Entity};
use tokio::sync::watch;

use super::*;
use crate::test_support::install_language;
use forge_bus::NullEventLogRepo;
use forge_host::test_support::{runtime, sandboxed_provider};
use forge_storage::test_support::seed_action;
use forge_test_support::toggled_step;
use forge_ui_base::test_support::settle_until;

const GATED: &str = "test.gated";

struct GatedStep(watch::Receiver<bool>);

impl forge_registry::StepCatalogEntry for GatedStep {
    fn category(&self) -> forge_registry::SubActionCategory {
        forge_registry::SubActionCategory::Delay
    }
    fn label(&self) -> &str {
        GATED
    }
    fn summary(&self) -> &str {
        GATED
    }
    fn search_text(&self) -> &str {
        GATED
    }
    fn icon_name(&self) -> &str {
        "bolt"
    }
}

#[async_trait::async_trait]
impl forge_registry::SubActionRunner for GatedStep {
    fn id(&self) -> &str {
        GATED
    }

    async fn execute(
        &self,
        _: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, GATED);
        let mut gate = self.0.clone();
        tokio::select! {
            opened = gate.wait_for(|open| *open) => assert!(opened.is_ok(), "the gate outlives the run"),
            () = ctx.cancel.cancelled() => {}
        }
        (timer.success(), None)
    }
}

pub(super) struct Engine {
    pub(super) bus: Arc<EventBus>,
    pub(super) scheduler: QueueSchedulerHandle,
    pub(super) queue_id: QueueId,
}

pub(super) async fn engine_over(
    provider: &Arc<dyn DataProvider>,
    sub_actions: SubActionRegistry,
) -> (Engine, forge_engine::ActionEngineHandle) {
    let queue = provider
        .queue_repo()
        .get(forge_types::DEFAULT_QUEUE_ID)
        .await
        .unwrap()
        .expect("migrations seed the default queue");
    let queue_id = queue.id;
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: Catalog::new(
            provider.action_repo(),
            provider.trigger_instance_repo(),
            provider.catalog_revision(),
        ),
        actions: provider.action_repo(),
        history: provider.history_repo(),
        sub_action_registry: Arc::new(sub_actions),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    let scheduler = QueueScheduler::spawn(engine.clone(), Arc::clone(&bus), vec![queue]);
    (
        Engine {
            bus,
            scheduler,
            queue_id,
        },
        engine,
    )
}

pub struct WatchedRig {
    pub rt: tokio::runtime::Runtime,
    pub bus: Arc<EventBus>,
    pub scheduler: QueueSchedulerHandle,
    pub action: Action,
    gate: watch::Sender<bool>,
    _sandbox: (Arc<dyn DataProvider>, tempfile::TempDir),
}

impl WatchedRig {
    pub fn new(cx: &mut gpui::TestAppContext) -> Self {
        install_language(forge_storage::Language::En);
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let (gate, opened) = watch::channel(false);
        let (provider, engine, action) = rt.block_on(async {
            let provider = sandboxed_provider().await;
            let action_id = seed_action(&provider, "Scene", vec![toggled_step(GATED, true)]).await;
            let action = provider
                .action_repo()
                .get(action_id)
                .await
                .unwrap()
                .expect("the seeded action is stored");
            let mut sub_actions = SubActionRegistry::new();
            sub_actions
                .register(Box::new(GatedStep(opened)))
                .expect("the gated step registers");
            let (engine, _) = engine_over(&provider, sub_actions).await;
            (provider, engine, action)
        });
        assert_eq!(action.queue_id, engine.queue_id);
        Self {
            rt,
            bus: engine.bus,
            scheduler: engine.scheduler,
            action,
            gate,
            _sandbox: provider.into_parts(),
        }
    }

    pub fn open_gate(&self) {
        self.gate.send_replace(true);
    }

    pub fn settle_until(
        &self,
        cx: &mut gpui::TestAppContext,
        reached: impl FnMut(&mut gpui::TestAppContext) -> bool,
    ) {
        settle_until(cx, &self.rt, reached);
    }

    pub fn settle_until_step_runs(
        &self,
        cx: &mut gpui::TestAppContext,
        modal: &Entity<TestRunModal>,
    ) {
        self.settle_until(cx, |cx| modal.read_with(cx, step_runs));
    }
}

fn step_runs(modal: &TestRunModal, _: &App) -> bool {
    matches!(modal.run, RunControl::Live(_)) && matches!(modal.rows[0].status, RowStatus::Running)
}

pub fn press_run_again(modal: &mut TestRunModal, cx: &mut Context<TestRunModal>) {
    modal.run_test_again(cx);
}

pub fn toasts(cx: &mut gpui::TestAppContext) -> Vec<(ToastKind, String)> {
    cx.update(|cx| {
        cx.global::<Toasts>()
            .items()
            .iter()
            .map(|toast| (toast.kind, toast.message.to_string()))
            .collect()
    })
}
