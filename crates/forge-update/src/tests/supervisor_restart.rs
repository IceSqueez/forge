use std::sync::{Arc, Mutex};

use rstest::rstest;

use super::harness::{
    DB_MAIN, DB_SHM, DB_WAL, FROM, FakeClock, FakeHost, FixedSchema, Fixture, LIVE_DB, NEW_BUILD,
    OLD_BUILD, SCHEMA, SNAPSHOT_DB, Spawn, TO, candidate_args, database_unit, settings,
};
use crate::apply_state::ApplyPhase;
use crate::{
    ApplyMode, ChildExit, DatabaseRestore, InstallLayout, OUTCOME_FILE, OUTCOME_FORMAT,
    RollbackReason, StartAction, SupervisorOutcome, UpdateError, UpdateReport,
    pending_start_action, take_update_report,
};

const CRASH_CODE: i32 = 101;

fn restart_fixture() -> Fixture {
    Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart)
}

#[derive(Clone, Copy)]
enum Unhealthy {
    NonZeroExit,
    Signal,
    HealthTimeout,
    SpawnFailure,
}

impl Unhealthy {
    fn spawn(self) -> Spawn {
        match self {
            Self::NonZeroExit => Spawn::exits(ChildExit::Code(CRASH_CODE)),
            Self::Signal => Spawn::exits(ChildExit::Terminated),
            Self::HealthTimeout => Spawn::hangs(),
            Self::SpawnFailure => Spawn::Fails,
        }
    }

    fn matches(self, reason: &RollbackReason) -> bool {
        match self {
            Self::NonZeroExit => {
                *reason
                    == RollbackReason::Crashed {
                        exit_code: Some(CRASH_CODE),
                    }
            }
            Self::Signal => *reason == RollbackReason::Crashed { exit_code: None },
            Self::HealthTimeout => *reason == RollbackReason::NoHealthSignal,
            Self::SpawnFailure => {
                matches!(reason, RollbackReason::LaunchFailed { detail } if !detail.is_empty())
            }
        }
    }
}

fn supervise_unhealthy(kind: Unhealthy, schema: Option<u32>) -> (Fixture, FakeHost) {
    let fixture = restart_fixture();
    let mut host = fixture.host([kind.spawn()]);
    fixture.supervise(&mut host, schema).unwrap();
    (fixture, host)
}

fn reported_database(fixture: &Fixture) -> DatabaseRestore {
    match take_update_report(&fixture.data_dir, FROM).unwrap() {
        Some(UpdateReport::RolledBack { database, .. }) => database,
        other => panic!("expected a rolled-back report, got {other:?}"),
    }
}

fn supervise_healthy(schema: Option<u32>) -> (Fixture, FakeHost) {
    let fixture = restart_fixture();
    let mut host = fixture.host([Spawn::reports_healthy_at(fixture.data_dir.clone(), 1)]);
    fixture.supervise(&mut host, schema).unwrap();
    (fixture, host)
}

mod health {
    use super::*;

    #[derive(Clone, Copy)]
    enum Healthy {
        Marker,
        CleanExit,
        CrashAfterMarker,
    }

    fn candidate(kind: Healthy, fixture: &Fixture) -> Spawn {
        match kind {
            Healthy::Marker => Spawn::reports_healthy_at(fixture.data_dir.clone(), 1),
            Healthy::CleanExit => Spawn::exits(ChildExit::Code(0)),
            Healthy::CrashAfterMarker => {
                let data_dir = fixture.data_dir.clone();
                Spawn::child(move |_| {
                    crate::write_health_marker(&data_dir, TO).unwrap();
                    Some(ChildExit::Code(1))
                })
            }
        }
    }

    #[rstest]
    #[case::marker(Healthy::Marker)]
    #[case::clean_exit(Healthy::CleanExit)]
    #[case::crash_after_marker(Healthy::CrashAfterMarker)]
    fn confirms_update_on_signal(#[case] kind: Healthy) {
        let fixture = restart_fixture();
        let mut host = fixture.host([candidate(kind, &fixture)]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA + 1)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::Updated);
        assert_eq!(fixture.running_build(), NEW_BUILD);
    }

    #[test]
    fn ignores_marker_for_other_version() {
        let fixture = restart_fixture();
        let data_dir = fixture.data_dir.clone();
        let mut host = fixture.host([Spawn::child(move |_| {
            crate::write_health_marker(&data_dir, FROM).unwrap();
            None
        })]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert!(matches!(
            take_update_report(&fixture.data_dir, FROM).unwrap(),
            Some(UpdateReport::RolledBack {
                reason: RollbackReason::NoHealthSignal,
                ..
            })
        ));
    }

    #[test]
    fn ignores_marker_from_before_launch() {
        let fixture = restart_fixture();
        std::fs::write(
            crate::HealthMarker::path_in(&fixture.data_dir),
            serde_json::to_vec(&crate::HealthMarker {
                version: TO.to_owned(),
            })
            .unwrap(),
        )
        .unwrap();
        let mut host = fixture.host([Spawn::hangs()]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::RolledBack);
    }
}

mod candidate {
    use super::*;

    #[test]
    fn launched_on_new_build_with_flag() {
        let fixture = restart_fixture();
        let mut host = fixture.host([Spawn::reports_healthy_at(fixture.data_dir.clone(), 0)]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        let launches = host.launches();
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0].program, fixture.launch_executable());
        assert_eq!(launches[0].args, candidate_args());
        assert_eq!(launches[0].watched.as_deref(), Some(NEW_BUILD));
    }

    #[test]
    fn left_running_when_healthy() {
        let fixture = restart_fixture();
        let mut host = fixture.host([Spawn::reports_healthy_at(fixture.data_dir.clone(), 2)]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(host.kills(), 0);
    }
}

mod confirmed {
    use super::*;

    #[test]
    fn deletes_backup() {
        let (fixture, _) = supervise_healthy(Some(SCHEMA + 1));

        assert!(!fixture.previous().exists());
    }

    #[test]
    fn keeps_snapshot_beside_migrated_database() {
        let (fixture, _) = supervise_healthy(Some(SCHEMA + 1));

        assert_eq!(std::fs::read(&fixture.snapshot).unwrap(), SNAPSHOT_DB);
        assert_eq!(
            std::fs::read(fixture.data_dir.join(DB_MAIN)).unwrap(),
            LIVE_DB
        );
    }

    #[test]
    fn clears_records() {
        let (fixture, _) = supervise_healthy(Some(SCHEMA));

        assert!(fixture.records_cleared());
    }

    #[test]
    fn leaves_no_outcome() {
        let (fixture, _) = supervise_healthy(Some(SCHEMA));

        assert_eq!(take_update_report(&fixture.data_dir, TO).unwrap(), None);
    }
}

mod update_report {
    use super::*;

    #[test]
    fn seen_only_by_target_version_while_supervised() {
        let fixture = restart_fixture();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let data_dir = fixture.data_dir.clone();
        let sink = Arc::clone(&seen);
        let mut host = fixture.host([Spawn::child(move |_| {
            let mut sink = sink.lock().unwrap();
            sink.push(take_update_report(&data_dir, TO).unwrap());
            sink.push(take_update_report(&data_dir, FROM).unwrap());
            Some(ChildExit::Code(0))
        })]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(
            *seen.lock().unwrap(),
            [
                Some(UpdateReport::Updated {
                    previous_version: FROM.to_owned(),
                    version: TO.to_owned(),
                }),
                None,
            ]
        );
    }

    #[test]
    fn reads_rollback_record_without_installer_flag() {
        let fixture = restart_fixture();
        let record = serde_json::json!({
            "format": OUTCOME_FORMAT,
            "report": {
                "kind": "rolled_back",
                "failed_version": TO,
                "restored_version": FROM,
                "reason": { "kind": "no_health_signal" },
                "database": { "kind": "unchanged" },
            },
        });
        std::fs::write(
            fixture.data_dir.join(OUTCOME_FILE),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();

        let report = take_update_report(&fixture.data_dir, FROM).unwrap();

        assert_eq!(
            report,
            Some(UpdateReport::RolledBack {
                failed_version: TO.to_owned(),
                restored_version: FROM.to_owned(),
                reason: RollbackReason::NoHealthSignal,
                database: DatabaseRestore::Unchanged,
                installer_still_lists_failed: false,
            })
        );
    }

    #[test]
    fn rollback_report_taken_once() {
        let fixture = restart_fixture();
        let mut host = fixture.host([Spawn::exits(ChildExit::Code(2))]);
        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        let first = take_update_report(&fixture.data_dir, FROM).unwrap();
        let second = take_update_report(&fixture.data_dir, FROM).unwrap();

        assert!(matches!(first, Some(UpdateReport::RolledBack { .. })));
        assert_eq!(second, None);
    }
}

mod unhealthy {
    use super::*;

    #[rstest]
    #[case::non_zero_exit(Unhealthy::NonZeroExit)]
    #[case::signal(Unhealthy::Signal)]
    #[case::health_timeout(Unhealthy::HealthTimeout)]
    #[case::spawn_failure(Unhealthy::SpawnFailure)]
    fn restores_previous_build_byte_identical(#[case] kind: Unhealthy) {
        let fixture = restart_fixture();
        let mut host = fixture.host([kind.spawn()]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::RolledBack);
        assert_eq!(fixture.running_build(), OLD_BUILD);
        assert!(!fixture.previous().exists());
    }

    #[rstest]
    #[case::non_zero_exit(Unhealthy::NonZeroExit)]
    #[case::signal(Unhealthy::Signal)]
    #[case::health_timeout(Unhealthy::HealthTimeout)]
    #[case::spawn_failure(Unhealthy::SpawnFailure)]
    fn reports_rolled_back_with_reason(#[case] kind: Unhealthy) {
        let (fixture, _) = supervise_unhealthy(kind, Some(SCHEMA));

        match take_update_report(&fixture.data_dir, FROM).unwrap() {
            Some(UpdateReport::RolledBack {
                failed_version,
                restored_version,
                reason,
                ..
            }) => {
                assert_eq!(failed_version, TO);
                assert_eq!(restored_version, FROM);
                assert!(kind.matches(&reason), "{reason:?}");
            }
            other => panic!("expected a rolled-back report, got {other:?}"),
        }
    }

    #[rstest]
    #[case::non_zero_exit(Unhealthy::NonZeroExit)]
    #[case::signal(Unhealthy::Signal)]
    #[case::health_timeout(Unhealthy::HealthTimeout)]
    #[case::spawn_failure(Unhealthy::SpawnFailure)]
    fn relaunches_old_build_without_candidate_flag(#[case] kind: Unhealthy) {
        let (fixture, host) = supervise_unhealthy(kind, Some(SCHEMA));

        let launches = host.launches();
        assert_eq!(launches.len(), 2);
        let relaunch = &launches[1];
        assert_eq!(relaunch.program, fixture.launch_executable());
        assert!(relaunch.args.is_empty());
        assert_eq!(relaunch.watched.as_deref(), Some(OLD_BUILD));
    }

    #[rstest]
    #[case::non_zero_exit(Unhealthy::NonZeroExit)]
    #[case::signal(Unhealthy::Signal)]
    #[case::health_timeout(Unhealthy::HealthTimeout)]
    #[case::spawn_failure(Unhealthy::SpawnFailure)]
    fn clears_update_records(#[case] kind: Unhealthy) {
        let (fixture, _) = supervise_unhealthy(kind, Some(SCHEMA));

        assert!(fixture.records_cleared());
        assert_eq!(
            pending_start_action(&fixture.data_dir, FROM).unwrap(),
            StartAction::Continue
        );
    }
}

mod database {
    use super::*;

    #[rstest]
    #[case::schema_moved(Some(SCHEMA + 1))]
    #[case::schema_unknown(None)]
    fn restored_from_snapshot(#[case] schema: Option<u32>) {
        let (fixture, _) = supervise_unhealthy(Unhealthy::NonZeroExit, schema);

        let main = std::fs::read(fixture.data_dir.join(DB_MAIN)).unwrap();
        assert_eq!(main, SNAPSHOT_DB);
        assert!(!fixture.data_dir.join(DB_WAL).exists());
        assert!(!fixture.data_dir.join(DB_SHM).exists());
        assert_eq!(reported_database(&fixture), DatabaseRestore::Restored);
    }

    #[test]
    fn untouched_when_schema_unchanged() {
        let (fixture, _) = supervise_unhealthy(Unhealthy::NonZeroExit, Some(SCHEMA));

        let main = std::fs::read(fixture.data_dir.join(DB_MAIN)).unwrap();
        assert_eq!(main, LIVE_DB);
        assert!(fixture.data_dir.join(DB_WAL).exists());
        assert!(fixture.data_dir.join(DB_SHM).exists());
        assert_eq!(reported_database(&fixture), DatabaseRestore::Unchanged);
    }

    fn rolled_back_without_snapshot() -> Fixture {
        let fixture = restart_fixture();
        std::fs::remove_file(&fixture.snapshot).unwrap();
        let mut host = fixture.host([Spawn::exits(ChildExit::Code(CRASH_CODE))]);
        fixture.supervise(&mut host, Some(SCHEMA + 1)).unwrap();
        fixture
    }

    #[test]
    fn reports_missing_snapshot() {
        let fixture = rolled_back_without_snapshot();

        assert!(matches!(
            reported_database(&fixture),
            DatabaseRestore::Failed { .. }
        ));
    }

    #[test]
    fn keeps_live_database_when_snapshot_missing() {
        let fixture = rolled_back_without_snapshot();

        assert_eq!(
            std::fs::read(fixture.data_dir.join(DB_MAIN)).unwrap(),
            LIVE_DB
        );
        assert!(fixture.data_dir.join(DB_WAL).exists());
    }
}

mod deadline {
    use super::*;

    #[test]
    fn kills_running_candidate() {
        let (_, host) = supervise_unhealthy(Unhealthy::HealthTimeout, Some(SCHEMA));

        assert_eq!(host.kills(), 1);
    }

    #[test]
    fn rollback_fires_at_health_deadline() {
        let fixture = restart_fixture();
        let clock = FakeClock::new();
        let mut host = fixture.host([Spawn::hangs()]);

        fixture
            .supervise_with(&mut host, &clock, Some(SCHEMA))
            .unwrap();

        assert_eq!(clock.elapsed(), settings().health_timeout);
    }

    #[test]
    fn marker_on_last_poll_confirms_update() {
        let fixture = restart_fixture();
        let last_poll = u32::try_from(
            (settings().health_timeout - settings().poll_interval).as_secs()
                / settings().poll_interval.as_secs(),
        )
        .unwrap();
        let mut host = fixture.host([Spawn::reports_healthy_at(
            fixture.data_dir.clone(),
            last_poll,
        )]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::Updated);
    }

    #[test]
    fn rolls_back_after_grace_when_kill_ignored() {
        let fixture = restart_fixture();
        let clock = FakeClock::new();
        let mut host = fixture.host([Spawn::ignores_kill()]);

        let outcome = fixture
            .supervise_with(&mut host, &clock, Some(SCHEMA))
            .unwrap();

        assert_eq!(outcome, SupervisorOutcome::RolledBack);
        assert_eq!(
            clock.elapsed(),
            settings().health_timeout + settings().child_exit_grace
        );
    }
}

mod rollback {
    use super::*;

    fn supervise_without_backup() -> (Fixture, FakeHost, SupervisorOutcome) {
        let fixture = restart_fixture();
        let previous = fixture.previous();
        let mut host = fixture.host([Spawn::child(move |_| {
            std::fs::remove_file(&previous).unwrap();
            Some(ChildExit::Code(CRASH_CODE))
        })]);
        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();
        (fixture, host, outcome)
    }

    #[test]
    fn reports_failure_without_backup() {
        let (fixture, _, outcome) = supervise_without_backup();

        assert_eq!(outcome, SupervisorOutcome::RollbackFailed);
        assert!(matches!(
            take_update_report(&fixture.data_dir, FROM).unwrap(),
            Some(UpdateReport::RollbackFailed {
                reason: RollbackReason::Crashed {
                    exit_code: Some(CRASH_CODE)
                },
                ..
            })
        ));
    }

    #[test]
    fn skips_relaunch_without_backup() {
        let (_, host, _) = supervise_without_backup();

        assert_eq!(host.launches().len(), 1);
    }

    #[rstest]
    #[case::msi(InstallLayout::WindowsPerUserMsi, true)]
    #[case::portable(InstallLayout::WindowsPortable, false)]
    #[case::appimage(InstallLayout::LinuxAppImage, false)]
    #[case::app_bundle(InstallLayout::MacAppBundle, false)]
    fn warns_installer_lists_failed_version_only_for_msi(
        #[case] layout: InstallLayout,
        #[case] warns: bool,
    ) {
        let mut fixture = Fixture::file_layout(layout, ApplyMode::Restart);
        std::fs::rename(&fixture.target, fixture.previous()).unwrap();
        std::fs::write(&fixture.target, NEW_BUILD).unwrap();
        fixture.enter_phase(ApplyPhase::AwaitingHealth);
        let mut host = fixture.host([Spawn::exits(ChildExit::Code(5))]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::RolledBack);
        assert!(matches!(
            take_update_report(&fixture.data_dir, FROM).unwrap(),
            Some(UpdateReport::RolledBack {
                installer_still_lists_failed,
                ..
            }) if installer_still_lists_failed == warns
        ));
    }
}

mod supervisor_lock {
    use super::*;

    fn lock_held_at_each_launch_of_rollback() -> Vec<Option<bool>> {
        let fixture = restart_fixture();
        let mut host = fixture
            .host([Spawn::exits(ChildExit::Code(5))])
            .probing_the_lock_in(&fixture.data_dir);
        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();
        host.launches().iter().map(|l| l.lock_held).collect()
    }

    fn supervise_with_nothing_pending(
        data_dir: &std::path::Path,
        clock: &FakeClock,
    ) -> Result<SupervisorOutcome, UpdateError> {
        let unit = database_unit();
        crate::run_supervisor(crate::SupervisorContext {
            data_dir,
            database: &unit,
            settings: settings(),
            host: &mut FakeHost::new([]),
            clock,
            schema: &FixedSchema(None),
        })
    }

    #[test]
    fn held_through_candidate() {
        let held = lock_held_at_each_launch_of_rollback();

        assert_eq!(held.first(), Some(&Some(true)));
    }

    #[test]
    fn free_at_old_build_relaunch() {
        let held = lock_held_at_each_launch_of_rollback();

        assert_eq!(held.get(1), Some(&Some(false)));
    }

    #[test]
    fn free_when_failed_apply_relaunches_old_build() {
        let fixture = restart_fixture();
        std::fs::remove_file(&fixture.staged).unwrap();
        let mut host = fixture.host([]).probing_the_lock_in(&fixture.data_dir);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        let held: Vec<Option<bool>> = host.launches().iter().map(|l| l.lock_held).collect();
        assert_eq!(held, [Some(false)]);
    }

    #[test]
    fn refuses_second_supervisor() {
        let fixture = restart_fixture();
        let seen = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&seen);
        let data_dir = fixture.data_dir.clone();
        let mut host = fixture.host([Spawn::child(move |_| {
            let result = supervise_with_nothing_pending(&data_dir, &FakeClock::new());
            *sink.lock().unwrap() = Some(matches!(result, Err(UpdateError::SupervisorBusy)));
            Some(ChildExit::Code(0))
        })]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(*seen.lock().unwrap(), Some(true));
    }

    #[test]
    fn makes_regular_start_defer_to_supervisor() {
        let fixture = restart_fixture();
        let seen = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&seen);
        let data_dir = fixture.data_dir.clone();
        let mut host = fixture.host([Spawn::child(move |_| {
            *sink.lock().unwrap() = Some(pending_start_action(&data_dir, TO).unwrap());
            Some(ChildExit::Code(0))
        })]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(*seen.lock().unwrap(), Some(StartAction::SupervisorRunning));
    }

    #[cfg(unix)]
    #[test]
    fn retries_until_free() {
        let data = tempfile::tempdir().unwrap();
        let held = crate::supervisor_lock::SupervisorLock::try_acquire(data.path())
            .unwrap()
            .unwrap();
        let clock = FakeClock::new().on_first_sleep(move || drop(held));

        let outcome = supervise_with_nothing_pending(data.path(), &clock).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NothingPending);
        assert_eq!(clock.elapsed(), settings().file_retry_delay);
    }

    #[test]
    fn reports_busy_only_after_retry_budget() {
        let data = tempfile::tempdir().unwrap();
        let _held = crate::supervisor_lock::SupervisorLock::try_acquire(data.path())
            .unwrap()
            .unwrap();
        let clock = FakeClock::new();

        let result = supervise_with_nothing_pending(data.path(), &clock);

        let budget = settings().file_retry_delay * settings().file_retry_attempts;
        assert!(
            matches!(result, Err(UpdateError::SupervisorBusy)),
            "{result:?}"
        );
        assert_eq!(clock.elapsed(), budget);
    }
}
