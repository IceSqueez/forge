use std::path::{Component, Path, PathBuf};

use forge_paths::{AppPaths, BACKUPS_DIR_NAME};
use forge_storage::{CatalogRevision, DATABASE_FILE_NAME, RESTORE_AGE_OUT_MARKER_FILE_NAME};
use time::OffsetDateTime;

use crate::error::SqliteStorageError;
use crate::platform_age_out::PlatformAgeOut;
use crate::pool::SqlitePools;
use crate::tasks::retention_task::platform_data_cutoff;

const RESTORE_AGE_OUT_CHUNK_ROWS: u32 = 1_000;

pub(crate) async fn settle_restored_database(live: &SqlitePools, paths: &AppPaths) {
    let data_dir = paths.data_dir();
    let marker = data_dir.join(RESTORE_AGE_OUT_MARKER_FILE_NAME);
    let pre_restore_name = match tokio::fs::read_to_string(&marker).await {
        Ok(name) => name,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::warn!(%error, "restore age-out marker could not be read");
            return;
        }
    };
    let aged_out = age_out_live(live).await;
    let scrubbed = scrub_pre_restore_copy(&data_dir, pre_restore_name.trim()).await;
    if aged_out && scrubbed {
        if let Err(error) = tokio::fs::remove_file(&marker).await {
            tracing::warn!(%error, "restore age-out marker could not be removed");
        }
    } else {
        tracing::warn!("restore age-out is incomplete; it runs again on the next start");
    }
}

async fn age_out_live(live: &SqlitePools) -> bool {
    let cutoff = platform_data_cutoff(OffsetDateTime::now_utc());
    let age_out = PlatformAgeOut::new(live.clone(), CatalogRevision::new());
    match age_out
        .prune_everything_before(cutoff, RESTORE_AGE_OUT_CHUNK_ROWS)
        .await
    {
        Ok(removed) => {
            tracing::info!(
                removed_rows = removed,
                "restored database aged out platform data"
            );
            true
        }
        Err(error) => {
            tracing::warn!(%error, "restored database could not age out platform data");
            false
        }
    }
}

async fn scrub_pre_restore_copy(data_dir: &Path, pre_restore_name: &str) -> bool {
    let Some(database) = pre_restore_database(data_dir, pre_restore_name) else {
        return true;
    };
    match tokio::fs::try_exists(&database).await {
        Ok(true) => {}
        Ok(false) => return true,
        Err(error) => {
            tracing::warn!(%error, "pre-restore copy could not be checked");
            return false;
        }
    }
    match delete_platform_data_in(&database).await {
        Ok(()) => {
            tracing::info!("pre-restore copy no longer holds platform data");
            true
        }
        Err(error) => {
            tracing::warn!(%error, "pre-restore copy still holds platform data");
            false
        }
    }
}

fn pre_restore_database(data_dir: &Path, pre_restore_name: &str) -> Option<PathBuf> {
    let mut components = Path::new(pre_restore_name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(name)), None) => Some(
            data_dir
                .join(BACKUPS_DIR_NAME)
                .join(name)
                .join(DATABASE_FILE_NAME),
        ),
        _ => None,
    }
}

async fn delete_platform_data_in(database: &Path) -> Result<(), SqliteStorageError> {
    let escaped = database
        .display()
        .to_string()
        .replace('%', "%25")
        .replace('?', "%3F");
    let pools =
        crate::provider::SqliteBackend::migrate_and_gate(&format!("sqlite://{escaped}")).await?;
    let scrubbed = scrub(&pools).await;
    pools.close().await;
    scrubbed
}

async fn scrub(pools: &SqlitePools) -> Result<(), SqliteStorageError> {
    let mut tx = pools.writer().begin().await?;
    crate::snapshot::delete_platform_data(&mut tx).await?;
    tx.commit().await?;
    sqlx::query("VACUUM").execute(pools.writer()).await?;
    Ok(())
}
