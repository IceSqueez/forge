use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use forge_storage::{DataProvider, StorageError};
use forge_transfer::{
    PRE_UPDATE_SNAPSHOT_EXTENSION, TransferExclusivity, TransferGuard, backup_file_stem,
    backups_dir, unique_suffix,
};
use forge_update::{ApplyMode, HandoffPlan, HandoffRequest, StagedArtifact, UpdatableInstall};
use time::OffsetDateTime;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::maintenance_failure::update_failure;
use crate::update_check::CURRENT_VERSION;
use forge_ui_base::RepoFailure;

const HANDOFF_PREPARE_BUDGET: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub(crate) struct HandoffInput {
    pub(crate) install: UpdatableInstall,
    pub(crate) staged: StagedArtifact,
    pub(crate) to_version: String,
    pub(crate) mode: ApplyMode,
    pub(crate) data_dir: PathBuf,
    pub(crate) exclusivity: TransferExclusivity,
}

fn update_snapshot_path(data_dir: &Path, now: OffsetDateTime, suffix: &str) -> PathBuf {
    backups_dir(data_dir).join(format!(
        "{}.{PRE_UPDATE_SNAPSHOT_EXTENSION}",
        backup_file_stem(now, suffix)
    ))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HandoffError {
    Busy,
    Failed(RepoFailure),
}

pub(crate) async fn prepare_handoff(
    backend: Arc<dyn DataProvider>,
    input: HandoffInput,
) -> Result<(), HandoffError> {
    let Some(guard) = input.exclusivity.try_acquire() else {
        return Err(HandoffError::Busy);
    };
    prepare_handoff_holding(backend, input, guard)
        .await
        .map_err(HandoffError::Failed)
}

pub(crate) async fn prepare_handoff_holding(
    backend: Arc<dyn DataProvider>,
    input: HandoffInput,
    guard: TransferGuard,
) -> Result<(), RepoFailure> {
    let _guard = guard;
    write_handoff(backend, input).await
}

async fn write_handoff(
    backend: Arc<dyn DataProvider>,
    input: HandoffInput,
) -> Result<(), RepoFailure> {
    let dir = backups_dir(&input.data_dir);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(RepoFailure::from)?;
    let snapshot =
        update_snapshot_path(&input.data_dir, OffsetDateTime::now_utc(), &unique_suffix());
    let deadline = Instant::now() + HANDOFF_PREPARE_BUDGET;
    let exporter = Arc::clone(&backend);
    let target = snapshot.clone();
    let mut export = tokio::spawn(async move { exporter.export(&target).await });
    let exported = match tokio::time::timeout_at(deadline, &mut export).await {
        Ok(joined) => joined
            .map_err(RepoFailure::from)
            .and_then(|exported| exported.map_err(RepoFailure::from)),
        Err(elapsed) => {
            tokio::spawn(discard_once_settled(export, snapshot.clone()));
            Err(RepoFailure::operation(elapsed))
        }
    };
    let written = match exported {
        Ok(()) => write_plan(backend, input, snapshot.clone(), deadline).await,
        Err(failure) => Err(failure),
    };
    if written.is_err() {
        discard_snapshot(&snapshot).await;
    }
    written
}

async fn discard_snapshot(snapshot: &Path) {
    if let Err(error) = tokio::fs::remove_file(snapshot).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(%error, path = %snapshot.display(), "partial update snapshot could not be removed");
    }
}

async fn discard_once_settled(export: JoinHandle<Result<(), StorageError>>, snapshot: PathBuf) {
    match export.await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::debug!(%error, "abandoned update snapshot failed"),
        Err(error) => tracing::debug!(%error, "abandoned update snapshot did not finish"),
    }
    discard_snapshot(&snapshot).await;
}

async fn write_plan(
    backend: Arc<dyn DataProvider>,
    input: HandoffInput,
    snapshot: PathBuf,
    deadline: Instant,
) -> Result<(), RepoFailure> {
    let schema_version = tokio::time::timeout_at(deadline, backend.schema_version())
        .await
        .map_err(RepoFailure::operation)?
        .map_err(RepoFailure::from)?;
    let running = std::env::current_exe().map_err(RepoFailure::from)?;
    tokio::task::spawn_blocking(move || {
        let plan = HandoffPlan::new(HandoffRequest {
            install: &input.install,
            staged: &input.staged,
            from_version: CURRENT_VERSION,
            to_version: &input.to_version,
            database_snapshot: snapshot,
            schema_version,
            running_executable: &running,
            mode: input.mode,
        })?;
        plan.write(&input.data_dir)
    })
    .await
    .map_err(RepoFailure::from)?
    .map_err(update_failure)
}

#[cfg(test)]
mod tests {
    use forge_update::InstallLayout;
    use time::{Date, Month, PrimitiveDateTime, Time};

    use super::*;
    use crate::test_support::{
        pump, runtime, test_backend, test_backend_with_gated_export, test_backend_with_late_export,
        test_backend_with_stalling_export,
    };

    const STAGED_SIZE: u64 = 100;

    fn input(data_dir: &Path, exclusivity: &TransferExclusivity) -> HandoffInput {
        HandoffInput {
            install: UpdatableInstall {
                layout: InstallLayout::LinuxAppImage,
                target: data_dir.join("forge.AppImage"),
            },
            staged: StagedArtifact {
                path: data_dir.join(".forge-staged-forge.AppImage"),
                size: STAGED_SIZE,
            },
            to_version: "0.9.0".to_owned(),
            mode: ApplyMode::Restart,
            data_dir: data_dir.to_path_buf(),
            exclusivity: exclusivity.clone(),
        }
    }

    fn backups_entries(data_dir: &Path) -> usize {
        std::fs::read_dir(backups_dir(data_dir)).map_or(0, Iterator::count)
    }

    fn budget_exceeded(
        data_dir: &Path,
        exclusivity: &TransferExclusivity,
    ) -> Result<(), HandoffError> {
        let rt = runtime();
        let backend = test_backend_with_stalling_export();
        rt.block_on(async {
            tokio::time::pause();
            prepare_handoff(backend, input(data_dir, exclusivity)).await
        })
    }

    mod prepare_handoff {
        use super::*;

        #[test]
        fn busy_without_writing_while_transfer_runs() {
            let rt = runtime();
            let data = tempfile::tempdir().unwrap();
            let exclusivity = TransferExclusivity::new();
            let _running_backup = exclusivity.try_acquire().unwrap();
            let (backend, _) = test_backend();

            let result = rt.block_on(prepare_handoff(backend, input(data.path(), &exclusivity)));

            assert_eq!(
                (result, backups_entries(data.path())),
                (Err(HandoffError::Busy), 0)
            );
        }

        #[test]
        fn holds_exclusivity_while_snapshotting() {
            let rt = runtime();
            let data = tempfile::tempdir().unwrap();
            let exclusivity = TransferExclusivity::new();
            let (backend, gate) = test_backend_with_gated_export();
            let handoff = rt.spawn(prepare_handoff(backend, input(data.path(), &exclusivity)));
            pump(&rt);

            let held = exclusivity.is_held();

            gate.notify_one();
            rt.block_on(handoff).unwrap().unwrap_err();
            assert!(held);
        }

        #[test]
        fn releases_exclusivity_when_settled() {
            let rt = runtime();
            let data = tempfile::tempdir().unwrap();
            let exclusivity = TransferExclusivity::new();
            let (backend, gate) = test_backend_with_gated_export();
            let handoff = rt.spawn(prepare_handoff(backend, input(data.path(), &exclusivity)));
            pump(&rt);

            gate.notify_one();
            rt.block_on(handoff).unwrap().unwrap_err();

            assert!(!exclusivity.is_held());
        }
    }

    mod snapshot_budget {
        use super::*;

        #[test]
        fn fails_handoff_when_exceeded() {
            let data = tempfile::tempdir().unwrap();
            let exclusivity = TransferExclusivity::new();

            let result = budget_exceeded(data.path(), &exclusivity);

            assert!(matches!(result, Err(HandoffError::Failed(_))));
        }

        #[test]
        fn leaves_no_partial_file_when_exceeded() {
            let data = tempfile::tempdir().unwrap();
            let exclusivity = TransferExclusivity::new();

            budget_exceeded(data.path(), &exclusivity).unwrap_err();

            assert_eq!(backups_entries(data.path()), 0);
        }

        #[test]
        fn releases_exclusivity_when_exceeded() {
            let data = tempfile::tempdir().unwrap();
            let exclusivity = TransferExclusivity::new();

            budget_exceeded(data.path(), &exclusivity).unwrap_err();

            assert!(!exclusivity.is_held());
        }

        #[test]
        fn removes_snapshot_landing_after_budget() {
            let rt = runtime();
            let data = tempfile::tempdir().unwrap();
            let exclusivity = TransferExclusivity::new();
            let (backend, gate) = test_backend_with_late_export();

            rt.block_on(async {
                tokio::time::pause();
                let result = prepare_handoff(backend, input(data.path(), &exclusivity)).await;
                gate.notify_one();
                tokio::time::sleep(HANDOFF_PREPARE_BUDGET).await;
                result
            })
            .unwrap_err();

            assert_eq!(backups_entries(data.path()), 0);
        }
    }

    mod update_snapshot_path {
        use super::*;

        #[test]
        fn stamps_pre_update_database_in_backups_dir() {
            let data_dir = Path::new("/data/forge");
            let now = PrimitiveDateTime::new(
                Date::from_calendar_date(2026, Month::October, 15).unwrap(),
                Time::from_hms(9, 5, 7).unwrap(),
            )
            .assume_utc();

            let path = update_snapshot_path(data_dir, now, "a1b2c3");

            assert_eq!(
                path,
                backups_dir(data_dir).join("forge-backup-20261015-090507Z-a1b2c3.pre-update.db")
            );
        }
    }
}
