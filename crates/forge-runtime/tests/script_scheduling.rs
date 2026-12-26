#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use crate::common::stub_provider::StubProvider;
use forge_events::test_support::NullPublisher;
use forge_test_support::{FixedClock, fixed_now};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::{CatchUpSettle, EngineError, ScheduledRunsHandle, SchedulingContext};
use forge_engine::{MAX_SCHEDULE_DELAY, MIN_LATE_TOLERANCE};
use forge_engine::{OutsideRunParts, ScriptCatalog};
use forge_registry::{RunContext, SubActionRegistry};
use forge_runtime::{FrozenRuntime, RuntimeWiringParts};
use forge_script::{
    ActionScheduler, ScriptError, ScriptScheduleDue, ScriptSchedulePlacement, ScriptScheduleRequest,
};
use forge_storage::MockActionRepo;
use forge_storage::{DataProvider, MissedRunPolicy, ScheduledRun, StorageError};
use forge_storage_sqlite::SqliteBackend;
use forge_types::{ActionId, ArgStack, EventId, Queue, QueueId, SubActionOutcome, Variant};
use tempfile::TempDir;
use time::format_description::well_known::Rfc3339;

const HOUR: Duration = Duration::from_secs(60 * 60);
const RAID_KEY: &str = "raid-thanks";
const INLINE_SCRIPT_KIND_ID: &str = "script.run.inline";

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
    error.to_string()
}

fn shown<T>(result: Result<T, ScriptError>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

async fn fixed_clock_runtime(dp: Arc<dyn DataProvider>) -> FrozenRuntime {
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    common::frozen_runtime(RuntimeWiringParts {
        paths: forge_paths::AppPaths::at(std::env::temp_dir().join("forge-tests")),
        config: forge_engine::EngineTunables::default(),
        date_names: forge_bus::DateNamesHandle::default(),
        clock: Arc::new(FixedClock),
        ..common::wiring_parts(dp, bus).await
    })
    .await
}

fn script_scheduler(scripts: &ScriptCatalog, args: ArgStack) -> Arc<dyn ActionScheduler> {
    scripts
        .action_scheduler(SchedulingContext::outside_any_run(args))
        .expect("the wired script registry can schedule")
}

struct Harness {
    backend: Arc<SqliteBackend>,
    _media: TempDir,
    queue_id: QueueId,
    scheduled_runs: ScheduledRunsHandle,
    scripts: Arc<ScriptCatalog>,
    steps: Arc<SubActionRegistry>,
}

impl Harness {
    async fn new() -> Self {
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
        let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;
        let queue = Queue {
            id: QueueId::new(),
            name: "scheduled".to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::new(8).unwrap(),
        };
        dp.queue_repo().save(&queue).await.unwrap();
        let runtime = fixed_clock_runtime(dp).await;
        runtime
            .scheduled_runs_worker
            .start(CatchUpSettle::immediately());
        Self {
            backend,
            _media: media,
            queue_id: queue.id,
            scheduled_runs: runtime.scheduled_runs,
            scripts: runtime.scripts,
            steps: runtime.sub_action_registry,
        }
    }

    async fn action_named(&self, name: &str) -> ActionId {
        let action =
            forge_test_support::sequential_action(ActionId::new(), name, self.queue_id, Vec::new());
        self.backend.action_repo().save(&action).await.unwrap();
        action.id
    }

    fn scheduler(&self, args: ArgStack) -> Arc<dyn ActionScheduler> {
        script_scheduler(&self.scripts, args)
    }

    async fn schedule(
        &self,
        request: ScriptScheduleRequest,
    ) -> Result<ScriptSchedulePlacement, ScriptError> {
        self.scheduler(ArgStack::new()).schedule(request).await
    }

    async fn pending(&self) -> Vec<ScheduledRun> {
        self.backend
            .scheduled_run_repo()
            .list_pending()
            .await
            .unwrap()
    }

    async fn placed(&self, placement: ScriptSchedulePlacement) -> ScheduledRun {
        self.pending()
            .await
            .into_iter()
            .find(|run| run.id.get() == placement.id)
            .expect("the reported run is pending")
    }
}

#[tokio::test]
async fn an_action_is_found_by_its_id_or_its_exact_name_ignoring_surrounding_spaces() {
    let harness = Harness::new().await;
    let greet = harness.action_named("Greet").await;
    harness.action_named("Greeting").await;

    for wanted in [
        greet.to_string(),
        format!("  {greet}\t"),
        "Greet".to_owned(),
        " Greet ".to_owned(),
    ] {
        let placement = harness.schedule(in_an_hour(&wanted)).await.unwrap();

        assert_eq!(
            harness.placed(placement).await.spec.target_action_id,
            greet,
            "{wanted:?}"
        );
    }
}

#[tokio::test]
async fn a_disabled_action_is_still_found_by_name() {
    let harness = Harness::new().await;
    let greet = harness.action_named("Greet").await;
    harness
        .backend
        .action_repo()
        .set_enabled(greet, false)
        .await
        .unwrap();

    let placement = harness.schedule(in_an_hour("Greet")).await.unwrap();

    assert_eq!(harness.placed(placement).await.spec.target_action_id, greet);
}

#[tokio::test]
async fn a_name_matching_no_live_action_exactly_is_unknown_and_places_nothing() {
    let harness = Harness::new().await;
    harness.action_named("Greet").await;
    let archived = harness.action_named("Farewell").await;
    harness
        .backend
        .action_repo()
        .archive(archived)
        .await
        .unwrap();

    for wanted in ["greet", "Gree", "Greet!", "Farewell", ""] {
        let result = harness.schedule(in_an_hour(wanted)).await;

        assert_eq!(
            shown(result),
            Err(ScriptError::UnknownScheduleTarget(wanted.to_owned()).to_string()),
            "{wanted:?}"
        );
    }
    assert!(harness.pending().await.is_empty());
}

#[tokio::test]
async fn an_id_of_no_live_action_is_refused_by_the_scheduler() {
    let harness = Harness::new().await;
    let archived = harness.action_named("Farewell").await;
    harness
        .backend
        .action_repo()
        .archive(archived)
        .await
        .unwrap();

    for id in [ActionId::new(), archived] {
        let result = harness.schedule(in_an_hour(&id.to_string())).await;

        assert_eq!(
            shown(result),
            Err(rejected(EngineError::ScheduleUnknownAction)),
            "{id}"
        );
    }
}

#[tokio::test]
async fn a_name_shared_by_several_actions_is_ambiguous_with_their_count() {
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
    assert!(harness.pending().await.is_empty());
}

#[tokio::test]
async fn a_failing_action_list_makes_name_lookup_unavailable() {
    let mut provider = StubProvider::idle();
    let mut actions = MockActionRepo::new();
    actions.expect_ids_named().returning(|_| {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    });
    provider.action_repo = Arc::new(actions);
    let runtime = fixed_clock_runtime(Arc::new(provider)).await;
    let scheduler = script_scheduler(&runtime.scripts, ArgStack::new());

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

#[tokio::test]
async fn a_stopped_scheduler_rejects_a_new_schedule_and_still_cancels_a_pending_run() {
    let harness = Harness::new().await;
    let greet = harness.action_named("Greet").await;
    let scheduler = harness.scheduler(ArgStack::new());
    scheduler
        .schedule(ScriptScheduleRequest {
            key: Some(RAID_KEY.to_owned()),
            ..in_an_hour(&greet.to_string())
        })
        .await
        .unwrap();
    harness
        .scheduled_runs
        .clone()
        .stop(std::time::Duration::from_secs(1))
        .await;

    let scheduled = scheduler.schedule(in_an_hour(&greet.to_string())).await;
    let cancelled = scheduler.cancel_by_key(RAID_KEY).await;

    assert_eq!(
        (shown(scheduled), shown(cancelled)),
        (Err(rejected(EngineError::SchedulerStopped)), Ok(true))
    );
}

#[tokio::test]
async fn a_delay_in_seconds_is_bounded_and_negative_delays_are_too_short() {
    let harness = Harness::new().await;
    harness.action_named("Greet").await;
    let too_short = Err(rejected(EngineError::DelayTooShort));
    let too_long = Err(rejected(EngineError::DelayTooLong));
    let max = i64::try_from(MAX_SCHEDULE_DELAY.as_secs()).unwrap();

    for (seconds, expected) in [
        (i64::MIN, too_short.clone()),
        (-1, too_short.clone()),
        (0, too_short.clone()),
        (59, too_short),
        (60, Ok(fixed_now() + Duration::from_secs(60))),
        (max, Ok(fixed_now() + MAX_SCHEDULE_DELAY)),
        (max + 1, too_long.clone()),
        (i64::MAX, too_long),
    ] {
        let result = harness
            .schedule(request("Greet", ScriptScheduleDue::AfterSeconds(seconds)))
            .await
            .map(|placement| placement.due_at);

        assert_eq!(shown(result), expected, "{seconds} s");
    }
}

#[tokio::test]
async fn a_due_time_is_read_from_rfc3339_text_unix_seconds_or_unix_text() {
    let harness = Harness::new().await;
    harness.action_named("Greet").await;
    let due = fixed_now() + HOUR;
    let unix = due.unix_timestamp();
    let offset = time::UtcOffset::from_hms(3, 0, 0).unwrap();

    for when in [
        text(&due.format(&Rfc3339).unwrap()),
        text(&due.to_offset(offset).format(&Rfc3339).unwrap()),
        Variant::Int(unix),
        text(&unix.to_string()),
    ] {
        let placement = harness
            .schedule(request("Greet", ScriptScheduleDue::At(when.clone())))
            .await
            .unwrap();

        assert_eq!(
            (
                placement.due_at,
                harness.placed(placement).await.spec.due_at
            ),
            (due, due),
            "{when:?}"
        );
    }
}

#[tokio::test]
async fn an_unreadable_due_time_is_refused_naming_the_due_date_time() {
    let harness = Harness::new().await;
    harness.action_named("Greet").await;

    for when in [text("next tuesday"), text(""), Variant::Int(i64::MAX)] {
        let result = harness
            .schedule(request("Greet", ScriptScheduleDue::At(when.clone())))
            .await;

        assert!(
            matches!(&result, Err(ScriptError::ScheduleRejected(reason)) if reason.starts_with("due date-time:")),
            "{when:?}: {result:?}"
        );
    }
    assert!(harness.pending().await.is_empty());
}

#[tokio::test]
async fn a_due_time_not_ahead_of_now_is_too_soon() {
    let harness = Harness::new().await;
    harness.action_named("Greet").await;

    for due in [fixed_now() - HOUR, fixed_now()] {
        let result = harness
            .schedule(request(
                "Greet",
                ScriptScheduleDue::At(Variant::Int(due.unix_timestamp())),
            ))
            .await;

        assert_eq!(
            shown(result),
            Err(rejected(EngineError::DueTooSoon)),
            "{due}"
        );
    }
}

#[tokio::test]
async fn skip_if_late_minutes_maps_to_the_stored_policy_within_its_bounds() {
    let harness = Harness::new().await;
    harness.action_named("Greet").await;
    let min_minutes = i64::try_from(MIN_LATE_TOLERANCE.as_secs() / 60).unwrap();
    let out_of_range = Err(rejected(EngineError::LateToleranceOutOfRange));

    for (minutes, expected) in [
        (None, Ok(MissedRunPolicy::RunLateOnce)),
        (
            Some(min_minutes),
            Ok(MissedRunPolicy::SkipIfLateBy(MIN_LATE_TOLERANCE)),
        ),
        (Some(min_minutes - 1), out_of_range.clone()),
        (Some(-1), out_of_range.clone()),
        (Some(i64::MAX), out_of_range),
    ] {
        let placed = harness
            .schedule(ScriptScheduleRequest {
                skip_if_late_minutes: minutes,
                ..in_an_hour("Greet")
            })
            .await;
        let policy = match placed {
            Ok(placement) => Ok(harness.placed(placement).await.spec.missed_run_policy),
            Err(e) => Err(e),
        };

        assert_eq!(shown(policy), expected, "{minutes:?}");
    }
}

#[tokio::test]
async fn a_run_scheduled_outside_any_run_has_no_origin_and_inherits_only_when_asked() {
    let harness = Harness::new().await;
    harness.action_named("Greet").await;
    let args = ArgStack::new().set("user".to_owned(), text("ice"));

    for (inherit_args, expected_args) in [
        (true, BTreeMap::from([("user".to_owned(), text("ice"))])),
        (false, BTreeMap::new()),
    ] {
        let placement = harness
            .scheduler(args.clone())
            .schedule(ScriptScheduleRequest {
                inherit_args,
                ..in_an_hour("Greet")
            })
            .await
            .unwrap();
        let spec = harness.placed(placement).await.spec;

        assert_eq!(
            (
                spec.args,
                spec.scheduled_by_action,
                spec.scheduled_by_run,
                spec.trigger_event_id
            ),
            (expected_args, None, None, None),
            "inherit_args {inherit_args}"
        );
    }
}

struct NothingDisabled;

impl forge_types::IntegrationAvailability for NothingDisabled {
    fn is_disabled(&self, _: &forge_types::IntegrationId) -> bool {
        false
    }
}

#[tokio::test]
async fn a_script_run_outside_any_action_schedules_with_the_arguments_it_was_given() {
    let harness = Harness::new().await;
    let greet = harness.action_named("Greet").await;
    let args = ArgStack::new().set("user".to_owned(), text("ice"));
    let host = harness.scripts.host_outside_any_run(
        OutsideRunParts {
            globals: harness.backend.globals_repo(),
            settings: harness.backend.settings_repo(),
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
        (spec.target_action_id, spec.args, spec.trigger_event_id),
        (
            greet,
            BTreeMap::from([("user".to_owned(), text("ice"))]),
            None
        )
    );
}

#[tokio::test]
async fn cancel_by_key_reports_whether_a_pending_run_held_the_key() {
    let harness = Harness::new().await;
    harness.action_named("Greet").await;
    harness
        .schedule(ScriptScheduleRequest {
            key: Some(RAID_KEY.to_owned()),
            ..in_an_hour("Greet")
        })
        .await
        .unwrap();
    let scheduler = harness.scheduler(ArgStack::new());

    let first = scheduler.cancel_by_key(RAID_KEY).await;
    let second = scheduler.cancel_by_key(RAID_KEY).await;

    assert_eq!((shown(first), shown(second)), (Ok(true), Ok(false)));
}

#[tokio::test]
async fn an_inline_script_step_schedules_with_its_run_as_the_cause_and_its_variables() {
    let harness = Harness::new().await;
    let greet = harness.action_named("Greet").await;
    let runner = harness.steps.get(INLINE_SCRIPT_KIND_ID).unwrap();
    let mut config = runner.default_config();
    config.insert(
        "body".to_owned(),
        text(r#"forge::schedule::after("Greet", 3600, #{key: "raid-thanks"});"#),
    );
    let stack = ArgStack::new().set("user".to_owned(), text("ice"));
    let cause = EventId::new();
    let ctx = RunContext::leaf(&stack, 0, cause, &NullPublisher);

    let (telemetry, _) = runner.execute(&config, &ctx).await;

    assert!(
        matches!(telemetry.outcome, SubActionOutcome::Success),
        "{:?}",
        telemetry.outcome
    );
    let spec = harness.pending().await.remove(0).spec;
    assert_eq!(
        (
            spec.target_action_id,
            spec.key,
            spec.trigger_event_id,
            spec.args
        ),
        (
            greet,
            Some(RAID_KEY.to_owned()),
            Some(cause),
            BTreeMap::from([("user".to_owned(), text("ice"))])
        )
    );
}
