use std::path::Path;

use forge_durable::{sync_dir, sync_parent, write_atomically};
use forge_paths::credentials_key_path_in;
use forge_storage::{DATABASE_FILE_NAME, RESTORE_AGE_OUT_MARKER_FILE_NAME};
use forge_update::update_in_flight;

use crate::bundle::durable_fs::{
    copy_atomically, exists, remove_dir_all_if_present, remove_file_if_present,
};
use crate::bundle::layout::ARCHIVE_ROOT;
use crate::bundle::naming::fresh_pre_restore_dir;
use crate::error::TransferError;
use crate::full::restore_journal::{RestoreJournal, RestorePhase, backup_scope_entries};
use crate::full::restore_marker::RestoreMarker;
use crate::full::restore_outcome::{RestoreDeferral, RestoreOutcome, RestoreRollback};
use crate::full::stage::restore_staging_root;

pub fn apply_pending_restore(data_dir: &Path) -> Result<RestoreOutcome, TransferError> {
    if let Some(journal) = RestoreJournal::read(data_dir)? {
        tracing::info!(phase = ?journal.phase, "resuming an interrupted restore");
        return resume(data_dir, journal);
    }
    let marker = match RestoreMarker::read(data_dir) {
        Ok(Some(marker)) => marker,
        Ok(None) => {
            if let Err(error) = remove_dir_all_if_present(&restore_staging_root(data_dir)) {
                tracing::warn!(%error, "restore staging could not be removed");
            }
            return Ok(RestoreOutcome::NonePending);
        }
        Err(TransferError::MalformedRecord { .. }) => {
            return abandon(data_dir, RestoreRollback::MarkerUnreadable);
        }
        Err(e) => return Err(e),
    };
    let marked_staging = marker.staging_dir(data_dir);
    if let Ok(marked) = &marked_staging {
        remove_unmarked_staging(data_dir, marked);
    }
    if update_in_flight(data_dir)? {
        return Ok(RestoreOutcome::Deferred {
            reason: RestoreDeferral::UpdateInProgress,
        });
    }
    let Ok(staging_dir) = marked_staging else {
        return abandon(data_dir, RestoreRollback::MarkerUnreadable);
    };
    if !staging_dir
        .join(ARCHIVE_ROOT)
        .join(DATABASE_FILE_NAME)
        .is_file()
    {
        return abandon(data_dir, RestoreRollback::StagingMissing);
    }
    let journal = RestoreJournal::begin(
        staging_dir,
        fresh_pre_restore_dir(data_dir),
        credentials_key_path_in(data_dir),
    )?;
    journal.write(data_dir)?;
    run_forward(data_dir, journal)
}

fn remove_unmarked_staging(data_dir: &Path, marked: &Path) {
    let entries = match std::fs::read_dir(restore_staging_root(data_dir)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::warn!(%error, "restore staging could not be listed");
            return;
        }
    };
    for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
        if path != marked
            && let Err(error) = remove_dir_all_if_present(&path)
        {
            tracing::warn!(%error, path = %path.display(), "restore staging could not be removed");
        }
    }
}

fn resume(data_dir: &Path, journal: RestoreJournal) -> Result<RestoreOutcome, TransferError> {
    match journal.phase.clone() {
        RestorePhase::SnapshottingCurrent => {
            start_rollback(data_dir, journal, RestoreRollback::Interrupted)
        }
        RestorePhase::PlacingStaged => place_then_commit(data_dir, journal),
        RestorePhase::Committed => commit(data_dir, journal),
        RestorePhase::RollingBack { reason } => roll_back(data_dir, &journal, reason),
    }
}

fn run_forward(
    data_dir: &Path,
    mut journal: RestoreJournal,
) -> Result<RestoreOutcome, TransferError> {
    if let Err(e) = snapshot_current(data_dir, &journal) {
        return start_rollback(data_dir, journal, failed(&e));
    }
    journal.advance(data_dir, RestorePhase::PlacingStaged)?;
    place_then_commit(data_dir, journal)
}

fn place_then_commit(
    data_dir: &Path,
    journal: RestoreJournal,
) -> Result<RestoreOutcome, TransferError> {
    if let Err(e) = place_staged(data_dir, &journal) {
        return start_rollback(data_dir, journal, failed(&e));
    }
    commit(data_dir, journal)
}

fn snapshot_current(data_dir: &Path, journal: &RestoreJournal) -> Result<(), TransferError> {
    std::fs::create_dir_all(&journal.snapshot_dir)?;
    for name in backup_scope_entries(&journal.categories) {
        let live = data_dir.join(&name);
        let kept = journal.snapshot_dir.join(&name);
        match (exists(&live)?, exists(&kept)?) {
            (true, false) => std::fs::rename(&live, &kept)?,
            (true, true) => return Err(blocked(&kept)),
            (false, _) => {}
        }
    }
    if journal.original_key {
        copy_atomically(&journal.credentials_key, &journal.snapshot_key_file())?;
    }
    sync_dir(data_dir)?;
    sync_dir(&journal.snapshot_dir)?;
    Ok(())
}

fn place_staged(data_dir: &Path, journal: &RestoreJournal) -> Result<(), TransferError> {
    for name in backup_scope_entries(&journal.categories) {
        let is_staged = journal.staged_entries.contains(&name);
        let live = data_dir.join(&name);
        if !is_staged && exists(&live)? {
            return Err(blocked(&live));
        }
    }
    let payload = journal.payload_dir();
    for name in &journal.staged_entries {
        let staged = payload.join(name);
        let live = data_dir.join(name);
        match (exists(&staged)?, exists(&live)?) {
            (true, false) => std::fs::rename(&staged, &live)?,
            (true, true) => return Err(blocked(&live)),
            (false, true) => {}
            (false, false) => return Err(blocked(&staged)),
        }
    }
    if journal.staged_key {
        copy_atomically(&journal.staged_key_file(), &journal.credentials_key)?;
    } else {
        remove_file_if_present(&journal.credentials_key)?;
        sync_parent(&journal.credentials_key)?;
    }
    sync_dir(data_dir)?;
    sync_dir(&payload)?;
    Ok(())
}

fn commit(data_dir: &Path, mut journal: RestoreJournal) -> Result<RestoreOutcome, TransferError> {
    tracing::info!("restore committing");
    if journal.phase != RestorePhase::Committed {
        journal.advance(data_dir, RestorePhase::Committed)?;
    }
    request_age_out(data_dir, &journal.snapshot_dir)?;
    RestoreMarker::clear(data_dir)?;
    RestoreJournal::clear(data_dir)?;
    if let Err(error) = remove_dir_all_if_present(&journal.staging_dir) {
        tracing::warn!(%error, path = %journal.staging_dir.display(), "restore staging could not be removed");
    }
    Ok(RestoreOutcome::Applied {
        pre_restore_snapshot: journal.snapshot_dir,
    })
}

fn request_age_out(data_dir: &Path, pre_restore_snapshot: &Path) -> Result<(), TransferError> {
    let pre_restore_name = match pre_restore_snapshot
        .file_name()
        .and_then(|name| name.to_str())
    {
        Some(name) => name,
        None => {
            tracing::warn!(
                path = %pre_restore_snapshot.display(),
                "pre-restore copy has no UTF-8 name; it keeps its platform data"
            );
            ""
        }
    };
    write_atomically(
        &data_dir.join(RESTORE_AGE_OUT_MARKER_FILE_NAME),
        pre_restore_name.as_bytes(),
    )?;
    Ok(())
}

fn start_rollback(
    data_dir: &Path,
    mut journal: RestoreJournal,
    reason: RestoreRollback,
) -> Result<RestoreOutcome, TransferError> {
    tracing::warn!(?reason, "restore rolling back");
    journal.advance(
        data_dir,
        RestorePhase::RollingBack {
            reason: reason.clone(),
        },
    )?;
    roll_back(data_dir, &journal, reason)
}

fn roll_back(
    data_dir: &Path,
    journal: &RestoreJournal,
    reason: RestoreRollback,
) -> Result<RestoreOutcome, TransferError> {
    if exists(&journal.snapshot_dir)? {
        return_placed_entries(data_dir, journal)?;
    }
    for name in backup_scope_entries(&journal.categories) {
        let kept = journal.snapshot_dir.join(&name);
        let live = data_dir.join(&name);
        match (exists(&kept)?, exists(&live)?) {
            (true, false) => std::fs::rename(&kept, &live)?,
            (true, true) => return Err(blocked(&live)),
            (false, _) => {}
        }
    }
    let kept_key = journal.snapshot_key_file();
    if !journal.original_key {
        remove_file_if_present(&journal.credentials_key)?;
        sync_parent(&journal.credentials_key)?;
    } else if exists(&kept_key)? {
        copy_atomically(&kept_key, &journal.credentials_key)?;
    }
    sync_dir(data_dir)?;
    remove_file_if_present(&kept_key)?;
    if let Err(error) = std::fs::remove_dir(&journal.snapshot_dir) {
        tracing::warn!(%error, path = %journal.snapshot_dir.display(), "empty pre-restore snapshot could not be removed");
    }
    sync_parent(&journal.snapshot_dir)?;
    RestoreMarker::clear(data_dir)?;
    RestoreJournal::clear(data_dir)?;
    if let Err(error) = remove_dir_all_if_present(&journal.staging_dir) {
        tracing::warn!(%error, path = %journal.staging_dir.display(), "restore staging could not be removed");
    }
    Ok(RestoreOutcome::RolledBack { reason })
}

fn return_placed_entries(data_dir: &Path, journal: &RestoreJournal) -> Result<(), TransferError> {
    let payload = journal.payload_dir();
    for name in &journal.staged_entries {
        let staged = payload.join(name);
        let live = data_dir.join(name);
        if exists(&live)? && !exists(&staged)? {
            std::fs::rename(&live, &staged)?;
        }
    }
    Ok(())
}

fn abandon(data_dir: &Path, reason: RestoreRollback) -> Result<RestoreOutcome, TransferError> {
    RestoreMarker::clear(data_dir)?;
    if let Err(error) = remove_dir_all_if_present(&restore_staging_root(data_dir)) {
        tracing::warn!(%error, "restore staging could not be removed");
    }
    Ok(RestoreOutcome::RolledBack { reason })
}

fn blocked(path: &Path) -> TransferError {
    TransferError::RestoreBlocked {
        path: path.display().to_string(),
    }
}

fn failed(error: &TransferError) -> RestoreRollback {
    RestoreRollback::Failed {
        error: error.to_string(),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use forge_paths::BACKUPS_DIR_NAME;

    use super::*;
    use crate::bundle::category::BackupCategory;

    fn committed_journal(data_dir: &Path, snapshot_name: &OsStr) -> RestoreJournal {
        RestoreJournal {
            format: 1,
            phase: RestorePhase::Committed,
            staging_dir: restore_staging_root(data_dir).join("staged"),
            snapshot_dir: data_dir.join(BACKUPS_DIR_NAME).join(snapshot_name),
            credentials_key: credentials_key_path_in(data_dir),
            original_key: false,
            staged_entries: Vec::new(),
            staged_key: false,
            categories: BackupCategory::all(),
        }
    }

    mod commit {
        use super::*;

        #[test]
        fn requests_age_out_when_pre_restore_name_not_utf8() {
            let data_dir = tempfile::tempdir().unwrap();
            let snapshot_name = OsStr::from_bytes(b"forge-pre-restore-\xff");

            let outcome = super::super::commit(
                data_dir.path(),
                committed_journal(data_dir.path(), snapshot_name),
            );

            let marker = std::fs::read(data_dir.path().join(RESTORE_AGE_OUT_MARKER_FILE_NAME));
            assert_eq!(
                (
                    matches!(outcome, Ok(RestoreOutcome::Applied { .. })),
                    marker.ok()
                ),
                (true, Some(Vec::new()))
            );
        }
    }
}
