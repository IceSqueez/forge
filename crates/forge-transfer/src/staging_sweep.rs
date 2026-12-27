use std::path::Path;

use crate::bundle::durable_fs::remove_dir_all_if_present;
use crate::error::TransferError;
use crate::pack::pack_staging_root;
use crate::setup::setup_staging_root;

pub fn sweep_import_staging(data_dir: &Path) -> Result<(), TransferError> {
    let packs = remove_dir_all_if_present(&pack_staging_root(data_dir));
    let setups = remove_dir_all_if_present(&setup_staging_root(data_dir));
    packs.and(setups).map_err(TransferError::from)
}

#[cfg(test)]
mod tests {
    mod sweep_import_staging {
        use std::path::{Path, PathBuf};

        use rstest::rstest;

        use super::super::sweep_import_staging;
        use crate::{
            RESTORE_MARKER_FILE, pack_staging_root, restore_staging_root, setup_staging_root,
        };

        fn leftover_in(root: &Path) -> PathBuf {
            let staged = root.join("01JLEFTOVER");
            std::fs::create_dir_all(&staged).unwrap();
            std::fs::write(staged.join("manifest.json"), b"{}").unwrap();
            staged
        }

        #[rstest]
        #[case::pack(pack_staging_root)]
        #[case::setup(setup_staging_root)]
        fn removes_staging_root(#[case] root_of: fn(&Path) -> PathBuf) {
            let data = tempfile::tempdir().unwrap();
            let root = root_of(data.path());
            leftover_in(&root);

            sweep_import_staging(data.path()).unwrap();

            assert!(!root.exists());
        }

        #[test]
        fn keeps_pending_restore() {
            let data = tempfile::tempdir().unwrap();
            let restore = leftover_in(&restore_staging_root(data.path()));
            let marker = data.path().join(RESTORE_MARKER_FILE);
            std::fs::write(&marker, b"{}").unwrap();

            sweep_import_staging(data.path()).unwrap();

            assert_eq!((restore.exists(), marker.exists()), (true, true));
        }

        #[test]
        fn succeeds_when_no_staging_exists() {
            let data = tempfile::tempdir().unwrap();

            assert!(sweep_import_staging(data.path()).is_ok());
        }

        #[test]
        fn returns_error_when_pack_staging_unremovable() {
            let data = tempfile::tempdir().unwrap();
            std::fs::write(pack_staging_root(data.path()), b"not a directory").unwrap();

            assert!(sweep_import_staging(data.path()).is_err());
        }

        #[test]
        fn still_removes_setup_staging_when_pack_staging_unremovable() {
            let data = tempfile::tempdir().unwrap();
            std::fs::write(pack_staging_root(data.path()), b"not a directory").unwrap();
            let setup = setup_staging_root(data.path());
            leftover_in(&setup);

            sweep_import_staging(data.path()).unwrap_err();

            assert!(!setup.exists());
        }
    }
}
