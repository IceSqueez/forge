use std::path::Path;

use forge_update::update_in_flight;

use crate::full::restore_journal::RestoreJournal;
use crate::safety_copies::kind::SafetyCopyKind;
use crate::safety_copies::selection::PruneExemptions;

pub(crate) fn exemptions_for(data_dir: &Path) -> PruneExemptions {
    let mut protection = PruneExemptions::default();
    match RestoreJournal::read(data_dir) {
        Ok(None) => {}
        Ok(Some(journal)) => {
            if let Some(name) = journal.snapshot_dir.file_name() {
                protection.names.insert(name.to_owned());
            }
        }
        Err(_) => {
            protection.kinds.insert(SafetyCopyKind::Restore);
        }
    }
    if update_in_flight(data_dir).unwrap_or(true) {
        protection.kinds.insert(SafetyCopyKind::Update);
    }
    protection
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use super::exemptions_for;
    use crate::full::restore_journal::{RESTORE_JOURNAL_FILE, RestoreJournal};
    use crate::safety_copies::kind::SafetyCopyKind;

    const SNAPSHOT_NAME: &str = "forge-pre-restore-20261022-090507Z-a1b2c3";

    fn journal_referencing(data_dir: &Path, snapshot_dir: PathBuf) {
        RestoreJournal::begin(
            data_dir.join("staging"),
            snapshot_dir,
            data_dir.join("credentials-key"),
        )
        .unwrap()
        .write(data_dir)
        .unwrap();
    }

    mod exemptions_for {
        use rstest::rstest;

        use super::*;

        #[test]
        fn protects_nothing_when_data_dir_settled() {
            let data = tempfile::tempdir().unwrap();

            let protection = exemptions_for(data.path());

            assert!(protection.names.is_empty() && protection.kinds.is_empty());
        }

        #[test]
        fn protects_only_pre_restore_copy_referenced_by_unsettled_journal() {
            let data = tempfile::tempdir().unwrap();
            journal_referencing(data.path(), data.path().join("backups").join(SNAPSHOT_NAME));

            let protection = exemptions_for(data.path());

            assert_eq!(
                (
                    protection.names.into_iter().collect::<Vec<_>>(),
                    protection.kinds.is_empty()
                ),
                (vec![OsString::from(SNAPSHOT_NAME)], true)
            );
        }

        #[rstest]
        #[case::not_json(&b"not json"[..])]
        #[case::unknown_format(&br#"{"format":0,"phase":"committed"}"#[..])]
        fn protects_every_pre_restore_copy_when_journal_unreadable(#[case] garbage: &[u8]) {
            let data = tempfile::tempdir().unwrap();
            std::fs::write(data.path().join(RESTORE_JOURNAL_FILE), garbage).unwrap();

            let protection = exemptions_for(data.path());

            assert!(protection.kinds.contains(&SafetyCopyKind::Restore));
        }

        #[test]
        fn protects_every_pre_update_copy_when_update_in_flight() {
            let data = tempfile::tempdir().unwrap();
            std::fs::write(data.path().join("update-apply.json"), b"{}").unwrap();

            let protection = exemptions_for(data.path());

            assert_eq!(
                protection.kinds.into_iter().collect::<Vec<_>>(),
                vec![SafetyCopyKind::Update]
            );
        }

        #[cfg(unix)]
        #[test]
        fn protects_every_pre_update_copy_when_update_state_unreadable() {
            let root = tempfile::tempdir().unwrap();
            let file = root.path().join("not-a-dir");
            std::fs::write(&file, b"x").unwrap();

            let protection = exemptions_for(&file.join("data"));

            assert!(protection.kinds.contains(&SafetyCopyKind::Update));
        }
    }
}
