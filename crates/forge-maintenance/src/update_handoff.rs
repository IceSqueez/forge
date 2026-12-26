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
