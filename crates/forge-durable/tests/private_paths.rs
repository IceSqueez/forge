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

mod create_private_dir_all {
    use super::*;

    #[test]
    fn creates_missing_dir_with_parents_owner_only() {
        let home = TempDir::new().unwrap();
        let data_dir = home.path().join("config").join("forge");

        create_private_dir_all(&data_dir).unwrap();

        assert_eq!(mode_of(&data_dir), OWNER_ONLY_DIR);
    }

    #[test]
    fn narrows_existing_wide_dir_to_owner() {
        let home = TempDir::new().unwrap();
        let data_dir = home.path().join("forge");
        fs::create_dir(&data_dir).unwrap();
        widen(&data_dir, WIDE_DIR);

        create_private_dir_all(&data_dir).unwrap();

        assert_eq!(mode_of(&data_dir), OWNER_ONLY_DIR);
    }
}

mod restrict_to_owner {
    use super::*;

    #[test]
    fn succeeds_when_file_is_missing() {
        let home = TempDir::new().unwrap();

        assert!(restrict_to_owner(&home.path().join("forge.db-wal")).is_ok());
    }
}

mod restrict_files_to_owner {
    use std::path::PathBuf;

    use super::*;

    struct LogsDir {
        _home: TempDir,
        log: PathBuf,
        nested: PathBuf,
    }

    fn restricted_logs_dir() -> LogsDir {
        let home = TempDir::new().unwrap();
        let log = home.path().join("forge.log.2026-12-23");
        let nested = home.path().join("archive");
        fs::write(&log, b"line").unwrap();
        widen(&log, WIDE_FILE);
        fs::create_dir(&nested).unwrap();
        widen(&nested, WIDE_DIR);

        restrict_files_to_owner(home.path()).unwrap();

        LogsDir {
            _home: home,
            log,
            nested,
        }
    }

    #[test]
    fn narrows_files_to_owner() {
        let logs = restricted_logs_dir();

        assert_eq!(mode_of(&logs.log), OWNER_ONLY_FILE);
    }

    #[test]
    fn leaves_subdirectories_unchanged() {
        let logs = restricted_logs_dir();

        assert_eq!(mode_of(&logs.nested), WIDE_DIR);
    }
}
