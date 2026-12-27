#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use forge_events::test_support::NullPublisher;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{CatchUpSettle, register_core_triggers};
use forge_events::EventSubscription;
use forge_registry::{RunContext, SubActionRegistry, effective_config};
use forge_runtime::{FrozenRuntime, RuntimeWiring};
use forge_steps::SCHEDULE_ACTION_KIND_ID;
use forge_storage::DataProvider;
use forge_types::{
    ActionId, ArgStack, EventId, Queue, QueueId, SubActionConfig, SubActionOutcome, SubActionStep,
    Variant,
};
use tempfile::TempDir;

const HANG_GUARD: Duration = Duration::from_secs(30);

struct Wired {
    dp: Arc<dyn DataProvider>,
    bus: Arc<EventBus>,
    runtime: FrozenRuntime,
    queue_id: QueueId,
    _media: TempDir,
}

async fn wired() -> Wired {
    let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
        .await
        .into_parts();
    let dp: Arc<dyn DataProvider> = Arc::new(backend);
    let queue_id = QueueId::new();
    dp.queue_repo()
        .save(&Queue {
            id: queue_id,
            name: "wired".to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::MIN,
        })
        .await
        .unwrap();
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let mut wiring = common::with_every_core_step(RuntimeWiring::new(
        common::wiring_parts(Arc::clone(&dp), Arc::clone(&bus)).await,
    ));
    register_core_triggers(wiring.triggers_mut()).unwrap();
    let runtime = wiring.freeze().await;
    Wired {
        dp,
        bus,
        runtime,
        queue_id,
        _media: media,
    }
}

async fn run(
    registry: &SubActionRegistry,
    kind_id: &str,
    pairs: &[(&str, Variant)],
) -> SubActionOutcome {
    let runner = registry.get(kind_id).unwrap();
    let overrides: SubActionConfig = pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect();
    let stack = ArgStack::new();
    let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
    runner
        .execute(
            &effective_config(&runner.default_config(), &overrides),
            &ctx,
        )
        .await
        .0
        .outcome
}

async fn action_done(sub: &mut EventSubscription, action_id: ActionId) -> bool {
    let target = action_id.to_string();
    tokio::time::timeout(HANG_GUARD, async {
        loop {
            match sub.recv().await {
                Ok(event)
                    if event.kind == "action.done"
                        && event.payload.get("action_id").and_then(|v| v.as_str())
                            == Some(target.as_str()) =>
                {
                    return true;
                }
                Ok(_) | Err(forge_events::EventsError::LaggingReceiver) => {}
                Err(_) => return false,
            }
        }
    })
    .await
    .unwrap_or(false)
}

mod fire_trigger_step {
    use super::*;

    #[tokio::test]
    async fn marks_run_with_chat_event_of_frozen_trigger_kinds() {
        let wired = wired().await;
        let mut events = wired.bus.subscribe();
        let bound = ActionId::new();
        let set_global = SubActionStep {
            kind_id: "core.globals.set".to_owned(),
            config: BTreeMap::from([
                ("name".to_owned(), Variant::String("captured".to_owned())),
                (
                    "value".to_owned(),
                    Variant::String(format!("%{}%", forge_registry::CHAT_EVENT_VARIABLE)),
                ),
            ]),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        };
        wired
            .dp
            .action_repo()
            .save(&forge_test_support::sequential_action(
                bound,
                "bound",
                wired.queue_id,
                vec![set_global],
            ))
            .await
            .unwrap();
        let instances = wired.dp.trigger_instance_repo();
        let instance = instances
            .upsert_default(forge_events::DONATION_RECEIVED_KIND, "Donation")
            .await
            .unwrap();
        instances.link_action(bound, instance).await.unwrap();

        run(
            &wired.runtime.sub_action_registry,
            "core.test.fire_trigger",
            &[("trigger_instance_id", Variant::String(instance.to_string()))],
        )
        .await;
        assert!(action_done(&mut events, bound).await);

        assert_eq!(
            wired.dp.globals_repo().get("captured").await.unwrap(),
            Some(Variant::String(
                forge_registry::ChatEventKind::Donation.wire_id().to_owned()
            ))
        );
    }
}

mod schedule_step {
    use super::*;

    #[tokio::test]
    async fn places_run_through_started_scheduled_runs_worker() {
        let wired = wired().await;
        let registry = Arc::clone(&wired.runtime.sub_action_registry);
        wired
            .runtime
            .scheduled_runs_worker
            .start(CatchUpSettle::immediately());
        let target = ActionId::new();
        wired
            .dp
            .action_repo()
            .save(&forge_test_support::sequential_action(
                target,
                "target",
                wired.queue_id,
                Vec::new(),
            ))
            .await
            .unwrap();

        let outcome = tokio::time::timeout(
            HANG_GUARD,
            run(
                &registry,
                SCHEDULE_ACTION_KIND_ID,
                &[("action_id", Variant::String(target.to_string()))],
            ),
        )
        .await
        .expect("the wired schedule step was never served");

        assert_eq!(
            (
                outcome,
                wired
                    .dp
                    .scheduled_run_repo()
                    .list_pending()
                    .await
                    .unwrap()
                    .len()
            ),
            (SubActionOutcome::Success, 1)
        );
    }
}
