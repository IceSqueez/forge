use async_trait::async_trait;
use forge_storage::{RealtimeConnection, RealtimeConnectionRepo, StorageError};
use forge_types::PlatformId;
use serde::{Deserialize, Serialize};

use crate::error::SqliteStorageError;
use crate::pool::SqlitePools;

const PUSHER_PROVIDER: &str = "pusher";

#[derive(Serialize, Deserialize)]
struct PusherSettings {
    app_key: String,
    cluster: String,
}

fn decode(provider: &str, settings: &str) -> Result<RealtimeConnection, StorageError> {
    match provider {
        PUSHER_PROVIDER => {
            let PusherSettings { app_key, cluster } = serde_json::from_str(settings)?;
            Ok(RealtimeConnection::Pusher { app_key, cluster })
        }
        other => {
            Err(SqliteStorageError::Decode(format!("unknown realtime provider '{other}'")).into())
        }
    }
}

fn encode(connection: &RealtimeConnection) -> Result<(&'static str, String), StorageError> {
    match connection {
        RealtimeConnection::Pusher { app_key, cluster } => {
            let settings = serde_json::to_string(&PusherSettings {
                app_key: app_key.clone(),
                cluster: cluster.clone(),
            })?;
            Ok((PUSHER_PROVIDER, settings))
        }
    }
}

pub struct SqliteRealtimeConnectionRepo {
    db: SqlitePools,
}

impl SqliteRealtimeConnectionRepo {
    pub fn new(db: SqlitePools) -> Self {
        Self { db }
    }
}

#[async_trait]
impl RealtimeConnectionRepo for SqliteRealtimeConnectionRepo {
    async fn get(&self, platform: PlatformId) -> Result<Option<RealtimeConnection>, StorageError> {
        let row = sqlx::query_as::<_, (String, String)>(
            "SELECT provider, settings FROM realtime_connections WHERE platform = ?",
        )
        .bind(platform.as_str())
        .fetch_optional(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        row.map(|(provider, settings)| decode(&provider, &settings))
            .transpose()
    }

    async fn replace(
        &self,
        platform: PlatformId,
        connection: &RealtimeConnection,
    ) -> Result<(), StorageError> {
        let (provider, settings) = encode(connection)?;
        sqlx::query(
            "INSERT OR REPLACE INTO realtime_connections (platform, provider, settings)
             VALUES (?, ?, ?)",
        )
        .bind(platform.as_str())
        .bind(provider)
        .bind(settings)
        .execute(self.db.writer())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        Ok(())
    }
}
