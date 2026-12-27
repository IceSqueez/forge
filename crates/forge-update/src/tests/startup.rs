use std::ffi::OsString;
use std::path::PathBuf;

use super::harness::{FROM, Fixture, NEW_BUILD, OLD_BUILD, SCHEMA, Spawn, TO, candidate_args};
use crate::apply_state::{ApplyPhase, ApplyState};
use crate::journal::UpdateJournal;
use crate::{
    ApplyFailure, ApplyMode, CANDIDATE_FLAG, ChildExit, HealthMarker, InstallLayout, LaunchRole,
    SUPERVISOR_FLAG, StartAction, SupervisorOutcome, UpdateReport, launch_role,
    pending_start_action, take_update_report, write_health_marker,
};

fn on_quit_applied() -> Fixture {
    let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::OnQuit);
    let mut host = fixture.host([]);
    fixture.supervise(&mut host, Some(SCHEMA)).unwrap();
    fixture
}

fn stale_at(phase: ApplyPhase) -> Fixture {
    let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart);
    set_phase(&fixture, phase);
    fixture
}

fn set_phase(fixture: &Fixture, phase: ApplyPhase) {
    let mut state = fixture.state.clone();
    state.phase = phase;
    state.write(&fixture.data_dir).unwrap();
}

mod on_quit {
    use super::*;

    #[test]
    fn first_start_hands_off() {
        let fixture = on_quit_applied();

        let action = pending_start_action(&fixture.data_dir, TO).unwrap();

        assert_eq!(action, StartAction::HandOff);
    }

    #[test]
    fn rolls_back_when_first_start_crashes() {
        let fixture = on_quit_applied();
        pending_start_action(&fixture.data_dir, TO).unwrap();
        let mut host = fixture.host([Spawn::exits(ChildExit::Code(134))]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::RolledBack);
        assert_eq!(fixture.running_build(), OLD_BUILD);
        assert_eq!(host.launches().last().unwrap().args, Vec::<OsString>::new());
    }
}

mod handed_off {
    use super::*;

    #[test]
    fn waits_for_starter() {
        let fixture = on_quit_applied();
        pending_start_action(&fixture.data_dir, TO).unwrap();
        let mut host = fixture.host([Spawn::reports_healthy_at(fixture.data_dir.clone(), 1)]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(host.parent_waits(), 1);
    }

    #[test]
    fn supervises_candidate_to_updated() {
        let fixture = on_quit_applied();
        pending_start_action(&fixture.data_dir, TO).unwrap();
        let mut host = fixture.host([Spawn::reports_healthy_at(fixture.data_dir.clone(), 1)]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::Updated);
        assert_eq!(host.launches()[0].args, candidate_args());
        assert!(!fixture.previous().exists());
        assert!(fixture.records_cleared());
    }

    #[test]
    fn launches_nothing_when_starter_never_exits() {
        let fixture = on_quit_applied();
        let mut host = fixture.host([]).parent_never_exits();

        let result = fixture.supervise(&mut host, Some(SCHEMA));

        assert!(matches!(
            result,
            Err(crate::UpdateError::ParentStillRunning)
        ));
        assert!(host.launches().is_empty());
        assert_eq!(fixture.running_build(), NEW_BUILD);
    }
}

mod stale_update {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::handed_off(ApplyPhase::HandedOff)]
    #[case::applying(ApplyPhase::Applying)]
    #[case::awaiting_health(ApplyPhase::AwaitingHealth)]
    fn hands_off_when_on_target_version(#[case] phase: ApplyPhase) {
        let fixture = stale_at(phase);

        let action = pending_start_action(&fixture.data_dir, TO).unwrap();

        assert_eq!(action, StartAction::HandOff);
        assert_eq!(fixture.phase(), Some(ApplyPhase::AwaitingFirstStart));
    }

    #[test]
    fn reported_interrupted_when_on_other_version() {
        let fixture = stale_at(ApplyPhase::Applying);

        let action = pending_start_action(&fixture.data_dir, FROM).unwrap();

        assert_eq!(action, StartAction::Continue);
        assert_eq!(
            take_update_report(&fixture.data_dir, FROM).unwrap(),
            Some(UpdateReport::NotApplied {
                version: TO.to_owned(),
                reason: ApplyFailure::Interrupted,
            })
        );
    }
}

mod interrupted_update {
    use super::*;

    #[test]
    fn drops_staged_file_with_records() {
        let fixture = stale_at(ApplyPhase::Applying);

        pending_start_action(&fixture.data_dir, FROM).unwrap();

        assert!(!fixture.staged.exists());
        assert!(fixture.records_cleared());
    }

    #[test]
    fn puts_previous_build_back() {
        let fixture = stale_at(ApplyPhase::Applying);
        std::fs::rename(&fixture.target, fixture.previous()).unwrap();

        pending_start_action(&fixture.data_dir, FROM).unwrap();

        assert_eq!(fixture.running_build(), OLD_BUILD);
        assert!(!fixture.previous().exists());
    }
}

mod half_written_records {
    use rstest::rstest;

    use super::*;

    enum Survivor {
        Journal,
        State,
    }

    #[rstest]
    #[case::journal_only(Survivor::Journal)]
    #[case::state_only(Survivor::State)]
    fn cleared_at_start(#[case] survivor: Survivor) {
        let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart);
        match survivor {
            Survivor::Journal => ApplyState::clear(&fixture.data_dir).unwrap(),
            Survivor::State => UpdateJournal::clear_blocking(&fixture.data_dir).unwrap(),
        }

        let action = pending_start_action(&fixture.data_dir, FROM).unwrap();

        assert_eq!(action, StartAction::Continue);
        assert!(fixture.records_cleared());
        assert_eq!(fixture.running_build(), OLD_BUILD);
    }

    #[test]
    fn leave_supervisor_nothing_pending() {
        let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart);
        ApplyState::clear(&fixture.data_dir).unwrap();
        let mut host = fixture.host([]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NothingPending);
        assert!(host.launches().is_empty());
        assert!(fixture.records_cleared());
    }
}

mod start {
    use super::*;

    #[test]
    fn continues_without_records() {
        let data = tempfile::tempdir().unwrap();

        let action = pending_start_action(data.path(), TO).unwrap();

        assert_eq!(action, StartAction::Continue);
    }
}

mod health_marker {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::no_state(None, false)]
    #[case::handed_off(Some(ApplyPhase::HandedOff), false)]
    #[case::applying(Some(ApplyPhase::Applying), false)]
    #[case::awaiting_first_start(Some(ApplyPhase::AwaitingFirstStart), false)]
    #[case::awaiting_health(Some(ApplyPhase::AwaitingHealth), true)]
    fn written_only_while_awaiting_health(
        #[case] phase: Option<ApplyPhase>,
        #[case] expected: bool,
    ) {
        let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart);
        match phase {
            Some(phase) => set_phase(&fixture, phase),
            None => ApplyState::clear(&fixture.data_dir).unwrap(),
        }

        let written = write_health_marker(&fixture.data_dir, TO).unwrap();

        assert_eq!(written, expected);
        assert_eq!(HealthMarker::path_in(&fixture.data_dir).exists(), expected);
    }

    #[test]
    fn names_running_version() {
        let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart);
        set_phase(&fixture, ApplyPhase::AwaitingHealth);

        write_health_marker(&fixture.data_dir, TO).unwrap();

        assert_eq!(
            crate::read_health_marker(&fixture.data_dir).unwrap(),
            Some(HealthMarker {
                version: TO.to_owned(),
            })
        );
    }
}

mod update_report {
    use super::*;

    #[test]
    fn absent_for_regular_start_without_supervisor() {
        let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart);
        set_phase(&fixture, ApplyPhase::AwaitingHealth);

        assert_eq!(take_update_report(&fixture.data_dir, TO).unwrap(), None);
    }
}

mod launch_role {
    use rstest::rstest;

    use super::*;

    fn data_dir() -> PathBuf {
        PathBuf::from("/data/Forge ü")
    }

    fn supervisor() -> LaunchRole {
        LaunchRole::Supervisor {
            data_dir: data_dir(),
        }
    }

    #[rstest]
    #[case::supervisor(vec![SUPERVISOR_FLAG.into(), data_dir().into()], supervisor())]
    #[case::candidate(vec![CANDIDATE_FLAG.into()], LaunchRole::Candidate)]
    #[case::candidate_then_supervisor(
        vec![CANDIDATE_FLAG.into(), SUPERVISOR_FLAG.into()],
        LaunchRole::Candidate
    )]
    #[case::empty(vec![], LaunchRole::Regular)]
    #[case::flag_not_first(vec!["--verbose".into(), CANDIDATE_FLAG.into()], LaunchRole::Regular)]
    #[case::supervisor_not_first(
        vec!["--verbose".into(), SUPERVISOR_FLAG.into(), data_dir().into()],
        LaunchRole::Regular
    )]
    fn reads_first_argument(#[case] args: Vec<OsString>, #[case] expected: LaunchRole) {
        assert_eq!(launch_role(args), expected);
    }

    #[rstest]
    #[case::supervisor_without_dir(SUPERVISOR_FLAG.to_owned())]
    #[case::candidate_with_value(format!("{CANDIDATE_FLAG}=1"))]
    #[case::unknown_flag("--forge-update".to_owned())]
    #[case::empty_string(String::new())]
    fn is_regular_for_unrecognised_flag(#[case] arg: String) {
        assert_eq!(launch_role(vec![OsString::from(arg)]), LaunchRole::Regular);
    }
}
