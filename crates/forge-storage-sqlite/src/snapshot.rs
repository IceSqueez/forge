use forge_storage::settings::core_settings;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection, SqliteConnection, SqlitePool};

use crate::platform_age_out::PlatformStore;

const SNAPSHOT_EXCLUDED_KEYS: [&str; 2] = [
    core_settings::BACKUP_SCHEDULE_LAST_SUCCESS_AT.name(),
    core_settings::BACKUP_SCHEDULE_CONTENT_FINGERPRINT.name(),
];

#[cfg(unix)]
const OWNER_ONLY_MODE: u32 = 0o600;

pub(crate) async fn create_owner_only_target(path: &std::path::Path) -> std::io::Result<()> {
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(OWNER_ONLY_MODE);
    match options.open(path).await {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            if tokio::fs::metadata(path).await?.len() == 0 {
                Ok(())
            } else {
                Err(error)
            }
        }
        Err(error) => Err(error),
    }
}

pub(crate) async fn vacuum_into(pool: &SqlitePool, target: &str) -> Result<(), sqlx::Error> {
    sqlx::query("VACUUM INTO ?")
        .bind(target)
        .execute(pool)
        .await?;
    scrub_snapshot(target).await
}

async fn scrub_snapshot(target: &str) -> Result<(), sqlx::Error> {
    let mut snapshot = SqliteConnectOptions::new()
        .filename(target)
        .connect()
        .await?;
    let mut tx = snapshot.begin().await?;
    sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES (?, ''), (?, '')")
        .bind(SNAPSHOT_EXCLUDED_KEYS[0])
        .bind(SNAPSHOT_EXCLUDED_KEYS[1])
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM settings WHERE key IN (?, ?)")
        .bind(SNAPSHOT_EXCLUDED_KEYS[0])
        .bind(SNAPSHOT_EXCLUDED_KEYS[1])
        .execute(&mut *tx)
        .await?;
    delete_platform_data(&mut tx).await?;
    tx.commit().await?;
    sqlx::query("VACUUM").execute(&mut snapshot).await?;
    snapshot.close().await
}

pub(crate) async fn delete_platform_data(db: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    for store in PlatformStore::ALL {
        sqlx::query(store.delete_every_row())
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}
