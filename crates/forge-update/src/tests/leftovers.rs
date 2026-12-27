use std::path::{Path, PathBuf};

use super::harness::{FROM, Fixture, NEW_BUILD, OLD_BUILD, SCHEMA, Spawn, TO, set_writable};
use crate::apply::files::failed_build_path;
use crate::apply_state::ApplyPhase;
use crate::leftovers::remember_leftovers;
use crate::supervisor_lock::SupervisorLock;
use crate::{ApplyMode, InstallLayout, StartAction, SupervisorOutcome, pending_start_action};

const RECORD_FILE: &str = "update-leftovers.json";
const LEFTOVER_BYTES: &[u8] = b"leftover";

fn record_path(data_dir: &Path) -> PathBuf {
    data_dir.join(RECORD_FILE)
}

fn restart_fixture() -> Fixture {
    Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart)
}

fn leftover_in(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("old-build");
    std::fs::write(&path, LEFTOVER_BYTES).unwrap();
    path
}

fn confirmed_with_a_locked_previous_build() -> (Fixture, PathBuf) {
    let mut fixture = restart_fixture();
    std::fs::rename(&fixture.target, fixture.previous()).unwrap();
    std::fs::write(&fixture.target, NEW_BUILD).unwrap();
    fixture.enter_phase(ApplyPhase::AwaitingHealth);
    let locked = fixture.root.path().join("locked");
    fixture.relocate_previous(&locked);
    set_writable(&locked, false);
    let mut host = fixture.host([Spawn::reports_healthy_at(fixture.data_dir.clone(), 1)]);

    let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

    assert_eq!(outcome, SupervisorOutcome::Updated);
    (fixture, locked)
}

fn failed_build_of(fixture: &Fixture) -> PathBuf {
    failed_build_path(&fixture.target).unwrap()
}

mod previous_build {
    use super::*;

    #[test]
    fn recorded_when_unremovable_after_confirmed_update() {
        let (fixture, locked) = confirmed_with_a_locked_previous_build();
        set_writable(&locked, true);

        assert!(fixture.previous().exists());
        assert!(record_path(&fixture.data_dir).exists());
        assert!(fixture.records_cleared());
    }

    #[test]
    fn next_start_removes_recorded_build_with_record() {
        let (fixture, locked) = confirmed_with_a_locked_previous_build();
        set_writable(&locked, true);

        let action = pending_start_action(&fixture.data_dir, TO).unwrap();

        assert_eq!(action, StartAction::Continue);
        assert!(!fixture.previous().exists());
        assert!(!record_path(&fixture.data_dir).exists());
    }
}

mod record {
    use rstest::rstest;

    use super::*;

    #[test]
    fn keeps_only_paths_start_could_not_remove() {
        let root = tempfile::tempdir().unwrap();
        let locked = root.path().join("locked");
        let stuck = leftover_in(&locked);
        let removable = leftover_in(&root.path().join("free"));
        remember_leftovers(root.path(), [stuck.clone(), removable.clone()]).unwrap();
        set_writable(&locked, false);

        pending_start_action(root.path(), FROM).unwrap();
        set_writable(&locked, true);
        let after_blocked_start = (stuck.exists(), removable.exists());
        std::fs::write(&removable, LEFTOVER_BYTES).unwrap();
        pending_start_action(root.path(), FROM).unwrap();

        assert_eq!(after_blocked_start, (true, false));
        assert!(!stuck.exists());
        assert!(removable.exists(), "a removed path must leave the record");
    }

    #[rstest]
    #[case::not_json(b"\xff\x00{".as_slice())]
    #[case::empty(b"".as_slice())]
    #[case::wrong_shape(br#"{"format":1}"#.as_slice())]
    fn corrupt_does_not_block_start(#[case] record: &[u8]) {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(record_path(root.path()), record).unwrap();

        let action = pending_start_action(root.path(), FROM).unwrap();

        assert_eq!(action, StartAction::Continue);
    }

    #[test]
    fn unknown_format_deletes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let named = leftover_in(&root.path().join("free"));
        let record = serde_json::json!({ "format": 2, "paths": [named] });
        std::fs::write(record_path(root.path()), record.to_string()).unwrap();

        let action = pending_start_action(root.path(), FROM).unwrap();

        assert_eq!(action, StartAction::Continue);
        assert!(named.exists());
    }

    #[test]
    fn new_leftover_cleaned_on_next_start_despite_corrupt_record() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(record_path(root.path()), b"not json").unwrap();
        let leftover = leftover_in(&root.path().join("free"));

        remember_leftovers(root.path(), [leftover.clone()]).unwrap();
        pending_start_action(root.path(), FROM).unwrap();

        assert!(!leftover.exists());
    }
}

mod leftover {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::first_start(Some(ApplyPhase::AwaitingFirstStart), FROM)]
    #[case::stale_update_on_target_version(None, TO)]
    fn untouched_while_journal_awaits_supervision(
        #[case] phase: Option<ApplyPhase>,
        #[case] running: &str,
    ) {
        let mut fixture = restart_fixture();
        if let Some(phase) = phase {
            fixture.enter_phase(phase);
        }
        let leftover = leftover_in(&fixture.root.path().join("free"));
        remember_leftovers(&fixture.data_dir, [leftover.clone()]).unwrap();

        let action = pending_start_action(&fixture.data_dir, running).unwrap();

        assert_eq!(action, StartAction::HandOff);
        assert!(leftover.exists());
        assert!(record_path(&fixture.data_dir).exists());
    }

    #[test]
    fn untouched_while_supervisor_runs() {
        let root = tempfile::tempdir().unwrap();
        let leftover = leftover_in(&root.path().join("free"));
        remember_leftovers(root.path(), [leftover.clone()]).unwrap();
        let _lock = SupervisorLock::try_acquire(root.path()).unwrap().unwrap();

        pending_start_action(root.path(), FROM).unwrap();

        assert!(leftover.exists());
    }
}

mod failed_build {
    use rstest::rstest;

    use super::*;

    enum Install {
        TargetInPlace,
        TargetRestorable,
        NoOtherBuild,
    }

    #[rstest]
    #[case::target_in_place(Install::TargetInPlace, false)]
    #[case::target_restored_from_backup(Install::TargetRestorable, false)]
    #[case::no_other_build(Install::NoOtherBuild, true)]
    fn kept_only_when_no_other_build_exists(#[case] install: Install, #[case] kept: bool) {
        let fixture = restart_fixture();
        let failed = failed_build_of(&fixture);
        std::fs::write(&failed, NEW_BUILD).unwrap();
        match install {
            Install::TargetInPlace => {}
            Install::TargetRestorable => {
                std::fs::rename(&fixture.target, fixture.previous()).unwrap();
            }
            Install::NoOtherBuild => std::fs::remove_file(&fixture.target).unwrap(),
        }

        let action = pending_start_action(&fixture.data_dir, FROM).unwrap();

        assert_eq!(action, StartAction::Continue);
        assert_eq!(failed.exists(), kept);
        assert_eq!(fixture.target.exists(), !kept);
        assert!(fixture.records_cleared());
    }

    fn unremovable_failed_build(fixture: &Fixture) -> PathBuf {
        let failed = failed_build_of(fixture);
        std::fs::create_dir(&failed).unwrap();
        std::fs::write(failed.join("forge"), NEW_BUILD).unwrap();
        set_writable(&failed, false);
        failed
    }

    #[test]
    fn keeps_records_when_unremovable() {
        let fixture = restart_fixture();
        let failed = unremovable_failed_build(&fixture);

        let blocked = pending_start_action(&fixture.data_dir, FROM);
        let records_kept = fixture.records_kept();
        set_writable(&failed, true);

        assert!(blocked.is_err());
        assert!(records_kept);
    }

    #[test]
    fn next_start_retries_removal() {
        let fixture = restart_fixture();
        let failed = unremovable_failed_build(&fixture);
        pending_start_action(&fixture.data_dir, FROM).unwrap_err();
        set_writable(&failed, true);

        let retried = pending_start_action(&fixture.data_dir, FROM).unwrap();

        assert_eq!(retried, StartAction::Continue);
        assert!(!failed.exists());
        assert!(fixture.records_cleared());
        assert_eq!(std::fs::read(&fixture.target).unwrap(), OLD_BUILD);
    }
}
