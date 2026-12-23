#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use forge_durable::{create_private_dir_all, restrict_files_to_owner, restrict_to_owner};
use tempfile::TempDir;

const OWNER_ONLY_FILE: u32 = 0o600;
const OWNER_ONLY_DIR: u32 = 0o700;
const WIDE_FILE: u32 = 0o644;
const WIDE_DIR: u32 = 0o755;
const PERMISSION_BITS: u32 = 0o777;

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & PERMISSION_BITS
}

fn widen(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_missing_private_directory_is_created_with_its_parents_and_owner_only() {
    let home = TempDir::new().unwrap();
    let data_dir = home.path().join("config").join("forge");

    create_private_dir_all(&data_dir).unwrap();

    assert_eq!(mode_of(&data_dir), OWNER_ONLY_DIR);
}

#[test]
fn an_existing_wider_directory_is_narrowed_to_its_owner() {
    let home = TempDir::new().unwrap();
    let data_dir = home.path().join("forge");
    fs::create_dir(&data_dir).unwrap();
    widen(&data_dir, WIDE_DIR);

    create_private_dir_all(&data_dir).unwrap();

    assert_eq!(mode_of(&data_dir), OWNER_ONLY_DIR);
}

#[test]
fn restricting_a_file_that_does_not_exist_succeeds() {
    let home = TempDir::new().unwrap();

    assert!(restrict_to_owner(&home.path().join("forge.db-wal")).is_ok());
}

#[test]
fn restricting_a_directory_narrows_its_files_and_leaves_subdirectories_alone() {
    let home = TempDir::new().unwrap();
    let logs = home.path();
    let log = logs.join("forge.log.2026-12-23");
    let nested = logs.join("archive");
    fs::write(&log, b"line").unwrap();
    widen(&log, WIDE_FILE);
    fs::create_dir(&nested).unwrap();
    widen(&nested, WIDE_DIR);

    restrict_files_to_owner(logs).unwrap();

    assert_eq!(
        (mode_of(&log), mode_of(&nested)),
        (OWNER_ONLY_FILE, WIDE_DIR)
    );
}
