#![expect(clippy::panic, clippy::unwrap_used, reason = "test fixtures")]
use std::path::PathBuf;

use forge_storage::DATABASE_FILE_NAME;

use forge_paths::CREDENTIALS_KEY_FILE_NAME;
use forge_transfer::{
    ARCHIVE_ROOT, RESTORE_MARKER_FILE, RestoreOutcome, apply_pending_restore, restore_staging_root,
};
use tempfile::TempDir;

use crate::common;
use common::write_file;

const STAGE_NAME: &str = "forge-backup-20261019-120000Z-abcdef";
const MODULE: &str = "restore_key_override_test::";
const ORIGINAL_OVERRIDDEN_KEY: &[u8] = b"original overridden key";
const DECOY_KEY: &[u8] = b"decoy key in the data dir";
const RESTORED_KEY: &[u8] = b"restored credentials key";

struct AppliedRestore {
    _data: TempDir,
    overridden: PathBuf,
    decoy: PathBuf,
    pre_restore_snapshot: PathBuf,
}

fn apply_restore_in_child_run(test_name: &str) -> Option<AppliedRestore> {
    let Some(overridden) = common::key_file_of_this_child_run() else {
        let keys = TempDir::new().unwrap();
        common::rerun_in_child_with_key_file(
            &format!("{MODULE}{test_name}"),
            &keys.path().join("forge.key"),
        );
        return None;
    };
    let data = TempDir::new().unwrap();
    write_file(&overridden, ORIGINAL_OVERRIDDEN_KEY);
    let decoy = data.path().join(CREDENTIALS_KEY_FILE_NAME);
    write_file(&decoy, DECOY_KEY);
    write_file(&data.path().join(DATABASE_FILE_NAME), b"original database");
    let payload = restore_staging_root(data.path())
        .join(STAGE_NAME)
        .join(ARCHIVE_ROOT);
    write_file(&payload.join(DATABASE_FILE_NAME), b"restored database");
    write_file(&payload.join(CREDENTIALS_KEY_FILE_NAME), RESTORED_KEY);
    write_file(
        &data.path().join(RESTORE_MARKER_FILE),
        format!(r#"{{"format":1,"staging":"{STAGE_NAME}"}}"#).as_bytes(),
    );

    let outcome = apply_pending_restore(data.path()).unwrap();

    let RestoreOutcome::Applied {
        pre_restore_snapshot,
    } = outcome
    else {
        panic!("expected Applied, got {outcome:?}");
    };
    Some(AppliedRestore {
        _data: data,
        overridden,
        decoy,
        pre_restore_snapshot,
    })
}

#[test]
fn writes_restored_key_to_overridden_key_file() {
    let Some(applied) = apply_restore_in_child_run("writes_restored_key_to_overridden_key_file")
    else {
        return;
    };

    assert_eq!(std::fs::read(&applied.overridden).unwrap(), RESTORED_KEY);
}

#[test]
fn leaves_data_dir_key_untouched() {
    let Some(applied) = apply_restore_in_child_run("leaves_data_dir_key_untouched") else {
        return;
    };

    assert_eq!(std::fs::read(&applied.decoy).unwrap(), DECOY_KEY);
}

#[test]
fn keeps_original_overridden_key_in_pre_restore_copy() {
    let Some(applied) =
        apply_restore_in_child_run("keeps_original_overridden_key_in_pre_restore_copy")
    else {
        return;
    };

    assert_eq!(
        std::fs::read(applied.pre_restore_snapshot.join(CREDENTIALS_KEY_FILE_NAME)).unwrap(),
        ORIGINAL_OVERRIDDEN_KEY
    );
}
