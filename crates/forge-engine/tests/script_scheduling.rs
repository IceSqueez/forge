#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::MIN_LATE_TOLERANCE;
use forge_engine::{
    ActionCancelRegistry, Catalog, CatchUpSettle, EngineError, OutsideRunParts, QueueScheduler,
    ScheduledRunsHandle, ScheduledRunsParts, SchedulingContext, ScriptApiDeps, ScriptCatalog,
    ScriptScheduling, spawn_action_engine, spawn_scheduled_runs,
};
use forge_events::test_support::NullPublisher;
use forge_registry::SubActionRegistry;
use forge_script::{
    ActionScheduler, ScriptError, ScriptScheduleDue, ScriptSchedulePlacement, ScriptScheduleRequest,
};
use forge_storage::{
    DataProvider, MissedRunPolicy, MockActionRepo, MockHistoryRepo, ScheduledRun, StorageError,
};
use forge_test_support::{FixedClock, fixed_now};
use forge_types::{ActionId, ArgStack, Queue, QueueId, Variant};
use rstest::rstest;
use tempfile::TempDir;
use time::format_description::well_known::Rfc3339;

const HOUR: Duration = Duration::from_secs(60 * 60);
const RAID_KEY: &str = "raid-thanks";

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn request(action: &str, due: ScriptScheduleDue) -> ScriptScheduleRequest {
    ScriptScheduleRequest {
        action_id_or_name: action.to_owned(),
        due,
        key: None,
        inherit_args: true,
        skip_if_late_minutes: None,
    }
}

fn in_an_hour(action: &str) -> ScriptScheduleRequest {
    request(
        action,
        ScriptScheduleDue::AfterSeconds(i64::try_from(HOUR.as_secs()).unwrap()),
    )
}

fn rejected(error: EngineError) -> String {
    ScriptError::ScheduleRejected(error.to_string()).to_string()
}

fn shown<T>(result: Result<T, ScriptError>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

struct NothingDisabled;

impl forge_types::IntegrationAvailability for NothingDisabled {
    fn is_disabled(&self, _: &forge_types::IntegrationId) -> bool {
        false
    }
}

struct Harness {
    dp: Arc<dyn DataProvider>,
    _media: TempDir,
    queue_id: QueueId,
    scheduled_runs: ScheduledRunsHandle,
    scheduling: ScriptScheduling,
}

impl Harness {
    async fn new() -> Self {
        let (backend, media) = forge_storage_sqlite::test_support::sandboxed_backend()
            .await
            .into_parts();
        let dp: Arc<dyn DataProvider> = Arc::new(backend);
        forge_storage::write_setting(
            dp.settings_repo().as_ref(),
            &forge_script::settings::TIMEOUT_MS,
            &10_000,
        )
        .await
        .unwrap();
        let queue = Queue {
            id: QueueId::new(),
            name: "scheduled".to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::new(8).unwrap(),
        };
        dp.queue_repo().save(&queue).await.unwrap();
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let catalog = Catalog::new(
            dp.action_repo(),
            dp.trigger_instance_repo(),
            dp.catalog_revision(),
        );
        let engine = spawn_action_engine(forge_engine::ActionEngineParts {
            bus: Arc::clone(&bus),
            catalog: Arc::clone(&catalog),
            actions: dp.action_repo(),
            history: Arc::new(MockHistoryRepo::new()),
            sub_action_registry: Arc::new(SubActionRegistry::new()),
            cancel_registry: Arc::new(ActionCancelRegistry::new()),
            date_names: forge_bus::DateNamesHandle::default(),
            config: forge_engine::EngineTunables::default(),
        });
        let queues = QueueScheduler::spawn(engine, Arc::clone(&bus), vec![queue.clone()]);
        let scheduled_runs = spawn_scheduled_runs(ScheduledRunsParts {
            repo: dp.scheduled_run_repo(),
            revision: dp.scheduled_run_revision(),
            catalog,
            actions: dp.action_repo(),
            queues,
            bus,
            clock: Arc::new(FixedClock),
            catch_up: CatchUpSettle::immediately(),
        });
        let scheduling = ScriptScheduling::new(scheduled_runs.clone(), dp.action_repo());
        Self {
            dp,
            _media: media,
            queue_id: queue.id,
            scheduled_runs,
            scheduling,
        }
    }

    async fn action_named(&self, name: &str) -> ActionId {
        let action =
            forge_test_support::sequential_action(ActionId::new(), name, self.queue_id, Vec::new());
        self.dp.action_repo().save(&action).await.unwrap();
        action.id
    }

    fn scheduler(&self, args: ArgStack) -> Arc<dyn ActionScheduler> {
        self.scheduling
            .for_context(SchedulingContext::outside_any_run(args))
    }

    async fn schedule(
        &self,
        request: ScriptScheduleRequest,
    ) -> Result<ScriptSchedulePlacement, ScriptError> {
        self.scheduler(ArgStack::new()).schedule(request).await
    }

    async fn pending(&self) -> Vec<ScheduledRun> {
        self.dp.scheduled_run_repo().list_pending().await.unwrap()
    }

    async fn placed(&self, placement: ScriptSchedulePlacement) -> ScheduledRun {
        self.pending()
            .await
            .into_iter()
            .find(|run| run.id.get() == placement.id)
            .expect("the reported run is pending")
    }
}

mod target_lookup {
    use super::*;

    #[rstest]
    #[case::exact_name("Greet")]
    #[case::name_with_surrounding_spaces(" Greet ")]
    #[tokio::test]
    async fn finds_action_by_exact_name(#[case] wanted: &str) {
        let harness = Harness::new().await;
        let greet = harness.action_named("Greet").await;
        harness.action_named("Greeting").await;

        let placement = harness.schedule(in_an_hour(wanted)).await.unwrap();

        assert_eq!(harness.placed(placement).await.spec.target_action_id, greet);
    }

    #[rstest]
    #[case::bare_id("", "")]
    #[case::id_with_surrounding_whitespace("  ", "\t")]
    #[tokio::test]
    async fn finds_action_by_id(#[case] before: &str, #[case] after: &str) {
        let harness = Harness::new().await;
        let greet = harness.action_named("Greet").await;

        let placement = harness
            .schedule(in_an_hour(&format!("{before}{greet}{after}")))
            .await
            .unwrap();

        assert_eq!(harness.placed(placement).await.spec.target_action_id, greet);
    }

    #[tokio::test]
    async fn finds_disabled_action_by_name() {
        let harness = Harness::new().await;
        let greet = harness.action_named("Greet").await;
        harness
            .dp
            .action_repo()
            .set_enabled(greet, false)
            .await
            .unwrap();

        let placement = harness.schedule(in_an_hour("Greet")).await.unwrap();

        assert_eq!(harness.placed(placement).await.spec.target_action_id, greet);
    }

    #[rstest]
    #[case::other_case("greet")]
    #[case::prefix("Gree")]
    #[case::extra_char("Greet!")]
    #[case::archived("Farewell")]
    #[case::empty("")]
    #[tokio::test]
    async fn refuses_name_matching_no_live_action_exactly(#[case] wanted: &str) {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;
        let archived = harness.action_named("Farewell").await;
        harness.dp.action_repo().archive(archived).await.unwrap();

        let result = harness.schedule(in_an_hour(wanted)).await;

        assert_eq!(
            shown(result),
            Err(ScriptError::UnknownScheduleTarget(wanted.to_owned()).to_string())
        );
    }

    #[tokio::test]
    async fn unknown_name_places_nothing() {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;

        harness.schedule(in_an_hour("Farewell")).await.unwrap_err();

        assert!(harness.pending().await.is_empty());
    }

    #[tokio::test]
    async fn refuses_unknown_action_id() {
        let harness = Harness::new().await;

        let result = harness
            .schedule(in_an_hour(&ActionId::new().to_string()))
            .await;

        assert_eq!(
            shown(result),
            Err(rejected(EngineError::ScheduleUnknownAction))
        );
    }

    #[tokio::test]
    async fn refuses_shared_name_as_ambiguous_with_count() {
        let harness = Harness::new().await;
        for _ in 0..3 {
            harness.action_named("Dup").await;
        }

        let result = harness.schedule(in_an_hour(" Dup ")).await;

        assert_eq!(
            shown(result),
            Err(ScriptError::AmbiguousScheduleTarget {
                name: "Dup".to_owned(),
                count: 3,
            }
            .to_string())
        );
    }

    #[tokio::test]
    async fn ambiguous_name_places_nothing() {
        let harness = Harness::new().await;
        for _ in 0..2 {
            harness.action_named("Dup").await;
        }

        harness.schedule(in_an_hour("Dup")).await.unwrap_err();

        assert!(harness.pending().await.is_empty());
    }

    #[tokio::test]
    async fn failing_action_list_makes_name_lookup_unavailable() {
        let harness = Harness::new().await;
        let mut actions = MockActionRepo::new();
        actions.expect_ids_named().returning(|_| {
            Err(StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        });
        let scheduler = ScriptScheduling::new(harness.scheduled_runs.clone(), Arc::new(actions))
            .for_context(SchedulingContext::outside_any_run(ArgStack::new()));

        let result = scheduler.schedule(in_an_hour("Greet")).await;

        assert_eq!(
            shown(result),
            Err(ScriptError::ActionsUnavailable(
                StorageError::Connection {
                    reason: "unavailable".to_owned()
                }
                .to_string()
            )
            .to_string())
        );
    }
}

mod stopped_scheduler {
    use super::*;

    async fn stopped_with_keyed_run() -> (Harness, ActionId) {
        let harness = Harness::new().await;
        let greet = harness.action_named("Greet").await;
        harness
            .schedule(ScriptScheduleRequest {
                key: Some(RAID_KEY.to_owned()),
                ..in_an_hour(&greet.to_string())
            })
            .await
            .unwrap();
        harness
            .scheduled_runs
            .clone()
            .stop(Duration::from_secs(1))
            .await;
        (harness, greet)
    }

    #[tokio::test]
    async fn refuses_new_schedule() {
        let (harness, greet) = stopped_with_keyed_run().await;

        let scheduled = harness.schedule(in_an_hour(&greet.to_string())).await;

        assert_eq!(
            shown(scheduled),
            Err(rejected(EngineError::SchedulerStopped))
        );
    }

    #[tokio::test]
    async fn still_cancels_pending_run_by_key() {
        let (harness, _) = stopped_with_keyed_run().await;

        let cancelled = harness
            .scheduler(ArgStack::new())
            .cancel_by_key(RAID_KEY)
            .await;

        assert_eq!(shown(cancelled), Ok(true));
    }
}

mod due {
    use super::*;

    #[rstest]
    #[case::most_negative(i64::MIN, Err(rejected(EngineError::DelayTooShort)))]
    #[case::negative(-1, Err(rejected(EngineError::DelayTooShort)))]
    #[case::one_minute(60, Ok(fixed_now() + Duration::from_secs(60)))]
    #[case::largest(i64::MAX, Err(rejected(EngineError::DelayTooLong)))]
    #[tokio::test]
    async fn delay_in_seconds_maps_onto_schedule_delay(
        #[case] seconds: i64,
        #[case] expected: Result<time::OffsetDateTime, String>,
    ) {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;

        let result = harness
            .schedule(request("Greet", ScriptScheduleDue::AfterSeconds(seconds)))
            .await
            .map(|placement| placement.due_at);

        assert_eq!(shown(result), expected);
    }

    #[tokio::test]
    async fn rfc3339_text_is_stored_as_due_time() {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;
        let due = fixed_now() + HOUR;
        let when = text(&due.format(&Rfc3339).unwrap());

        let placement = harness
            .schedule(request("Greet", ScriptScheduleDue::At(when)))
            .await
            .unwrap();

        assert_eq!(harness.placed(placement).await.spec.due_at, due);
    }

    #[tokio::test]
    async fn unreadable_text_is_refused_naming_due_date_time() {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;

        let result = harness
            .schedule(request(
                "Greet",
                ScriptScheduleDue::At(text("next tuesday")),
            ))
            .await;

        assert!(
            matches!(&result, Err(ScriptError::ScheduleRejected(reason)) if reason.starts_with("due date-time:")),
            "{result:?}"
        );
    }
}

mod skip_if_late_minutes {
    use super::*;

    fn min_minutes() -> i64 {
        i64::try_from(MIN_LATE_TOLERANCE.as_secs() / 60).unwrap()
    }

    #[tokio::test]
    async fn absent_value_stores_run_late_once() {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;

        let placement = harness.schedule(in_an_hour("Greet")).await.unwrap();

        assert_eq!(
            harness.placed(placement).await.spec.missed_run_policy,
            MissedRunPolicy::RunLateOnce
        );
    }

    #[tokio::test]
    async fn minutes_store_skip_policy_of_same_length() {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;

        let placement = harness
            .schedule(ScriptScheduleRequest {
                skip_if_late_minutes: Some(min_minutes()),
                ..in_an_hour("Greet")
            })
            .await
            .unwrap();

        assert_eq!(
            harness.placed(placement).await.spec.missed_run_policy,
            MissedRunPolicy::SkipIfLateBy(MIN_LATE_TOLERANCE)
        );
    }

    #[rstest]
    #[case::negative(-1)]
    #[case::overflowing_seconds(i64::MAX)]
    #[tokio::test]
    async fn out_of_range_minutes_are_refused(#[case] minutes: i64) {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;

        let placed = harness
            .schedule(ScriptScheduleRequest {
                skip_if_late_minutes: Some(minutes),
                ..in_an_hour("Greet")
            })
            .await;

        assert_eq!(
            shown(placed.map(|_| ())),
            Err(rejected(EngineError::LateToleranceOutOfRange))
        );
    }
}

mod outside_any_run {
    use super::*;

    #[rstest]
    #[case::inheriting(true, BTreeMap::from([("user".to_owned(), text("ice"))]))]
    #[case::not_inheriting(false, BTreeMap::new())]
    #[tokio::test]
    async fn stores_arguments_only_when_asked_to_inherit(
        #[case] inherit_args: bool,
        #[case] expected: BTreeMap<String, Variant>,
    ) {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;
        let args = ArgStack::new().set("user".to_owned(), text("ice"));

        let placement = harness
            .scheduler(args)
            .schedule(ScriptScheduleRequest {
                inherit_args,
                ..in_an_hour("Greet")
            })
            .await
            .unwrap();

        assert_eq!(harness.placed(placement).await.spec.args, expected);
    }

    #[tokio::test]
    async fn stores_no_origin() {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;

        let placement = harness.schedule(in_an_hour("Greet")).await.unwrap();

        let spec = harness.placed(placement).await.spec;
        assert_eq!(
            (
                spec.scheduled_by_action,
                spec.scheduled_by_run,
                spec.trigger_event_id
            ),
            (None, None, None)
        );
    }

    #[tokio::test]
    async fn script_schedules_with_arguments_it_was_given() {
        let harness = Harness::new().await;
        let greet = harness.action_named("Greet").await;
        let args = ArgStack::new().set("user".to_owned(), text("ice"));
        let scripts = ScriptCatalog::new(ScriptApiDeps {
            scheduling: Some(harness.scheduling.clone()),
            ..ScriptApiDeps::default()
        });
        let host = scripts.host_outside_any_run(
            OutsideRunParts {
                globals: harness.dp.globals_repo(),
                settings: harness.dp.settings_repo(),
                publisher: Arc::new(NullPublisher),
                integrations: Arc::new(NothingDisabled),
            },
            args.clone(),
        );

        let run = forge_script::run_inline(
            r#"forge::schedule::after("Greet", 3600);"#.to_owned(),
            forge_types::ScriptContract::default(),
            args,
            host,
            forge_types::ScriptId::new(),
        )
        .await;

        assert!(run.is_ok(), "{run:?}");
        let spec = harness.pending().await.remove(0).spec;
        assert_eq!(
            (spec.target_action_id, spec.args),
            (greet, BTreeMap::from([("user".to_owned(), text("ice"))]))
        );
    }
}

mod cancel_by_key {
    use super::*;

    async fn keyed_run() -> Harness {
        let harness = Harness::new().await;
        harness.action_named("Greet").await;
        harness
            .schedule(ScriptScheduleRequest {
                key: Some(RAID_KEY.to_owned()),
                ..in_an_hour("Greet")
            })
            .await
            .unwrap();
        harness
    }

    #[tokio::test]
    async fn reports_true_when_pending_run_held_key() {
        let harness = keyed_run().await;

        let cancelled = harness
            .scheduler(ArgStack::new())
            .cancel_by_key(RAID_KEY)
            .await;

        assert_eq!(shown(cancelled), Ok(true));
    }

    #[tokio::test]
    async fn reports_false_once_key_was_cancelled() {
        let harness = keyed_run().await;
        let scheduler = harness.scheduler(ArgStack::new());
        scheduler.cancel_by_key(RAID_KEY).await.unwrap();

        let again = scheduler.cancel_by_key(RAID_KEY).await;

        assert_eq!(shown(again), Ok(false));
    }
}
