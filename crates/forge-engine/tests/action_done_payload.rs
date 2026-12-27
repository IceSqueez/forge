#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{
    ActionCancelRegistry, Catalog, QueueAdmission, QueueScheduler, QueueSchedulerHandle,
    SchedulerRequest, spawn_action_engine,
};
use forge_events::{Event, EventSubscription};
use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRegistry, SubActionRunner,
};
use forge_storage::DataProvider;
use forge_types::{
    Action, ActionId, ArgStack, DEFAULT_QUEUE_ID, EventId, Queue, SubActionConfig,
    SubActionOutcome, SubActionStep, SubActionTelemetry, VerbatimText,
};
use rstest::rstest;
use serde_json::{Value, json};
use tempfile::TempDir;

const SUCCESS_KIND_ID: &str = "test.succeed";
const SKIPPED_KIND_ID: &str = "test.skip";
const FAILING_KIND_ID: &str = "test.fail";
const WAIT_KIND_ID: &str = "test.wait";
const FAILURE_REASON: &str = "scene not found";
const LONG_WAIT: Duration = Duration::from_secs(60);
const HANG_GUARD: Duration = Duration::from_secs(30);

enum Behavior {
    Ends(SubActionOutcome),
    WaitUnlessCancelled,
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
            Behavior::Ends(outcome) => (timer.finish(outcome.clone()), None),
            Behavior::WaitUnlessCancelled => {
                tokio::select! {
                    () = tokio::time::sleep(LONG_WAIT) => {}
                    () = ctx.cancel.cancelled() => {}
                }
                (timer.success(), None)
            }
        }
    }
}

struct Rig {
    dp: Arc<dyn DataProvider>,
    bus: Arc<EventBus>,
    sched: QueueSchedulerHandle,
    cancel: Arc<ActionCancelRegistry>,
    _media: TempDir,
}

async fn rig() -> Rig {
    let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
        .await
        .into_parts();
    let dp: Arc<dyn DataProvider> = Arc::new(backend);

    let mut registry = SubActionRegistry::new();
    for (id, behavior) in [
        (SUCCESS_KIND_ID, Behavior::Ends(SubActionOutcome::Success)),
        (
            SKIPPED_KIND_ID,
            Behavior::Ends(SubActionOutcome::Skipped(
                VerbatimText::new("condition false").into(),
            )),
        ),
        (
            FAILING_KIND_ID,
            Behavior::Ends(SubActionOutcome::Failed(
                VerbatimText::new(FAILURE_REASON).into(),
            )),
        ),
        (WAIT_KIND_ID, Behavior::WaitUnlessCancelled),
    ] {
        registry
            .register(Box::new(ScriptedRunner { id, behavior }))
            .unwrap();
    }

    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let cancel = Arc::new(ActionCancelRegistry::new());
    let engine = spawn_action_engine(forge_engine::ActionEngineParts {
        bus: Arc::clone(&bus),
        catalog: Catalog::new(
            dp.action_repo(),
            dp.trigger_instance_repo(),
            dp.catalog_revision(),
        ),
        actions: dp.action_repo(),
        history: dp.history_repo(),
        sub_action_registry: Arc::new(registry),
        cancel_registry: Arc::clone(&cancel),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    });
    let sched = QueueScheduler::spawn(
        engine,
        Arc::clone(&bus),
        vec![Queue {
            id: DEFAULT_QUEUE_ID,
            name: "default".to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::MIN,
        }],
    );
    Rig {
        dp,
        bus,
        sched,
        cancel,
        _media: media,
    }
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

async fn saved_action(rig: &Rig, name: &str, steps: Vec<SubActionStep>) -> Action {
    let action =
        forge_test_support::sequential_action(ActionId::new(), name, DEFAULT_QUEUE_ID, steps);
    rig.dp.action_repo().save(&action).await.unwrap();
    action
}

async fn dispatch(rig: &Rig, action: &Action, manual_test: bool) {
    rig.sched
        .dispatch(SchedulerRequest {
            queue_id: action.queue_id,
            action_id: action.id,
            trigger_event_id: EventId::new(),
            trigger_kind: None,
            manual_test,
            initial_args: ArgStack::new(),
            admission: QueueAdmission::default(),
        })
        .unwrap();
}

fn is_kind_for(ev: &Event, kind: &str, action: &Action) -> bool {
    ev.kind == kind && ev.payload.get("action_id") == Some(&json!(action.id.to_string()))
}

async fn events_until(sub: &mut EventSubscription, kind: &str, action: &Action) -> Vec<Event> {
    tokio::time::timeout(HANG_GUARD, async {
        let mut seen = Vec::new();
        loop {
            let ev = sub.recv().await.expect("the bus stays open");
            let matched = is_kind_for(&ev, kind, action);
            seen.push(ev);
            if matched {
                return seen;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no {kind} for the action arrived"))
}

async fn done_payload(rig: &Rig, action: &Action, manual_test: bool) -> Value {
    let mut sub = rig.bus.subscribe();
    dispatch(rig, action, manual_test).await;
    events_until(&mut sub, "action.done", action)
        .await
        .pop()
        .expect("events_until returns the matched event last")
        .payload
}

async fn done_payload_of_run_ending_with(kind_id: &str) -> Value {
    let rig = rig().await;
    let action = saved_action(&rig, kind_id, vec![step(kind_id)]).await;
    done_payload(&rig, &action, false).await
}

mod action_done {
    use super::*;

    #[rstest]
    #[case::manual_test(true)]
    #[case::live_run(false)]
    #[tokio::test]
    async fn reports_manual_test_flag_request_carried(#[case] manual_test: bool) {
        let rig = rig().await;
        let action = saved_action(&rig, "flagged", vec![]).await;

        let payload = done_payload(&rig, &action, manual_test).await;

        assert_eq!(payload["manual_test"], json!(manual_test));
    }

    #[tokio::test]
    async fn carries_action_display_name() {
        let rig = rig().await;
        let action = saved_action(&rig, "Привіт - shout out ✨", vec![]).await;

        let payload = done_payload(&rig, &action, false).await;

        assert_eq!(payload["action_name"], json!("Привіт - shout out ✨"));
    }

    #[rstest]
    #[case::succeeded_step(SUCCESS_KIND_ID, "success")]
    #[case::skipped_step(SKIPPED_KIND_ID, "success")]
    #[case::failed_step(FAILING_KIND_ID, "failed")]
    #[tokio::test]
    async fn reports_run_outcome(#[case] kind_id: &str, #[case] outcome: &str) {
        let payload = done_payload_of_run_ending_with(kind_id).await;

        assert_eq!(payload["outcome"], json!(outcome));
    }

    #[rstest]
    #[case::succeeded_step(SUCCESS_KIND_ID, None)]
    #[case::skipped_step(SKIPPED_KIND_ID, None)]
    #[case::failed_step(FAILING_KIND_ID, Some(FAILURE_REASON))]
    #[tokio::test]
    async fn carries_reason_only_for_failed_run(
        #[case] kind_id: &str,
        #[case] reason: Option<&str>,
    ) {
        let payload = done_payload_of_run_ending_with(kind_id).await;

        assert_eq!(payload.get("reason"), reason.map(|r| json!(r)).as_ref());
    }

    #[tokio::test]
    async fn is_not_published_for_cancelled_run() {
        let rig = rig().await;
        let cancelled = saved_action(&rig, "cancelled", vec![step(WAIT_KIND_ID)]).await;
        let next = saved_action(&rig, "next", vec![]).await;
        let mut sub = rig.bus.subscribe();

        dispatch(&rig, &cancelled, true).await;
        events_until(&mut sub, "action.start", &cancelled).await;
        assert_eq!(rig.cancel.cancel(cancelled.id), 1);
        dispatch(&rig, &next, false).await;
        let seen = events_until(&mut sub, "action.done", &next).await;

        assert!(
            !seen
                .iter()
                .any(|ev| is_kind_for(ev, "action.done", &cancelled)),
            "a cancelled run must not publish action.done before the next run on its queue finishes"
        );
    }
}
