use std::path::{Path, PathBuf};

use rstest::rstest;

use crate::UpdateError;
use crate::journal::{JOURNAL_FORMAT, UpdateJournal};

fn journal() -> UpdateJournal {
    UpdateJournal {
        format: JOURNAL_FORMAT,
        from_version: "0.6.1".to_owned(),
        to_version: "0.6.2".to_owned(),
        install_target: PathBuf::from("/opt/Forge ü/forge.AppImage"),
        previous_build: PathBuf::from("/opt/Forge ü/.forge-previous"),
        database_snapshot: PathBuf::from("/data/forge/pre-update.sqlite"),
        schema_version: 42,
    }
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn round_trips_unchanged() {
    let data = tempfile::tempdir().unwrap();

    journal().write_blocking(data.path()).unwrap();

    assert_eq!(
        UpdateJournal::read_blocking(data.path()).unwrap(),
        Some(journal())
    );
}

#[test]
fn write_leaves_only_journal_file() {
    let data = tempfile::tempdir().unwrap();

    journal().write_blocking(data.path()).unwrap();

    assert_eq!(entries(data.path()), ["update-journal.json"]);
}

#[test]
fn second_write_replaces_first() {
    let data = tempfile::tempdir().unwrap();
    journal().write_blocking(data.path()).unwrap();
    let mut newer = journal();
    newer.to_version = "0.6.3".to_owned();

    newer.write_blocking(data.path()).unwrap();

    assert_eq!(
        UpdateJournal::read_blocking(data.path()).unwrap(),
        Some(newer)
    );
}

#[test]
fn write_creates_missing_data_dir() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("not").join("yet");

    journal().write_blocking(&data).unwrap();

    assert_eq!(
        UpdateJournal::read_blocking(&data).unwrap(),
        Some(journal())
    );
}

#[test]
fn read_returns_none_without_file() {
    let data = tempfile::tempdir().unwrap();

    assert_eq!(UpdateJournal::read_blocking(data.path()).unwrap(), None);
}

#[test]
fn clear_removes_journal() {
    let data = tempfile::tempdir().unwrap();
    journal().write_blocking(data.path()).unwrap();

    UpdateJournal::clear_blocking(data.path()).unwrap();

    assert_eq!(UpdateJournal::read_blocking(data.path()).unwrap(), None);
}

#[test]
fn second_clear_succeeds() {
    let data = tempfile::tempdir().unwrap();
    journal().write_blocking(data.path()).unwrap();
    UpdateJournal::clear_blocking(data.path()).unwrap();

    let result = UpdateJournal::clear_blocking(data.path());

    assert!(result.is_ok(), "{result:?}");
}

fn future_format() -> Vec<u8> {
    let mut value = serde_json::to_value(journal()).unwrap();
    value["format"] = serde_json::json!(JOURNAL_FORMAT + 1);
    serde_json::to_vec(&value).unwrap()
}

fn missing_field() -> Vec<u8> {
    let mut value = serde_json::to_value(journal()).unwrap();
    value.as_object_mut().unwrap().remove("schema_version");
    serde_json::to_vec(&value).unwrap()
}

fn truncated() -> Vec<u8> {
    serde_json::to_vec(&journal()).unwrap()[..40].to_vec()
}

#[rstest]
#[case::empty(Vec::new())]
#[case::binary(vec![0xff, 0x00, 0xfe])]
#[case::truncated(truncated())]
#[case::future_format(future_format())]
#[case::missing_field(missing_field())]
fn read_reports_malformed(#[case] bytes: Vec<u8>) {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(UpdateJournal::path_in(data.path()), bytes).unwrap();

    let result = UpdateJournal::read_blocking(data.path());

    assert!(
        matches!(result, Err(UpdateError::MalformedRecord(_))),
        "{result:?}",
    );
}
