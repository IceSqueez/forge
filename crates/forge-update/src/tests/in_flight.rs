use std::path::Path;

use rstest::rstest;

use super::harness::Fixture;
use crate::apply_state::ApplyState;
use crate::journal::UpdateJournal;
use crate::{ApplyMode, InstallLayout, update_in_flight};

fn restart_fixture() -> Fixture {
    Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart)
}

fn apply_state_only(bytes: &[u8]) -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(ApplyState::path_in(data.path()), bytes).unwrap();
    data
}

#[test]
fn is_false_without_records() {
    let data = tempfile::tempdir().unwrap();

    assert!(!update_in_flight(data.path()).unwrap());
}

#[rstest]
#[case::empty(&b""[..])]
#[case::garbage(&[0xff, 0x00, 0xfe][..])]
fn is_true_for_any_record_content(#[case] bytes: &[u8]) {
    let data = apply_state_only(bytes);

    assert!(update_in_flight(data.path()).unwrap());
}

#[rstest]
#[case::apply_state_only(UpdateJournal::path_in)]
#[case::journal_only(ApplyState::path_in)]
fn is_true_with_single_record(#[case] cleared: fn(&Path) -> std::path::PathBuf) {
    let fixture = restart_fixture();
    std::fs::remove_file(cleared(&fixture.data_dir)).unwrap();

    assert!(update_in_flight(&fixture.data_dir).unwrap());
}

#[test]
fn is_true_with_full_handoff_plan() {
    let fixture = restart_fixture();

    assert!(update_in_flight(&fixture.data_dir).unwrap());
}

#[test]
fn is_true_when_record_is_directory() {
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir(UpdateJournal::path_in(data.path())).unwrap();

    assert!(update_in_flight(data.path()).unwrap());
}

#[cfg(unix)]
#[test]
fn is_true_when_record_is_dangling_symlink() {
    let data = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(
        data.path().join("missing-target"),
        ApplyState::path_in(data.path()),
    )
    .unwrap();

    assert!(update_in_flight(data.path()).unwrap());
}

#[cfg(unix)]
#[test]
fn errors_when_path_runs_through_file() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("not-a-dir");
    std::fs::write(&file, b"x").unwrap();

    assert!(update_in_flight(&file.join("data")).is_err());
}
