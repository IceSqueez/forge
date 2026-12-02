use async_trait::async_trait;
use forge_storage::incremented;
use forge_storage::{
    StorageError, UserGlobalEntry, UserGlobalKey, UserGlobalViewer, UserGlobalsRepo,
};
use forge_types::{PlatformId, Variant};

use crate::codec::epoch::{epoch_ms_now, from_epoch_ms};
use crate::error::SqliteStorageError;
use crate::pool::SqlitePools;
use crate::repos::provisional_adoption::{
    adopt_user_globals, login_has_provisional, login_held_only_by, login_holders,
};

const PROVISIONAL_PLATFORM: &str = "";

macro_rules! user_global_columns {
    () => {
        "broadcaster_id, platform, user_id, name, value, last_modified"
    };
}

pub struct SqliteUserGlobalsRepo {
    db: SqlitePools,
}

impl SqliteUserGlobalsRepo {
    pub fn new(db: SqlitePools) -> Self {
        Self { db }
    }
}

fn stored_viewer(viewer: &UserGlobalViewer) -> (&'static str, &str) {
    match viewer {
        UserGlobalViewer::Platform {
            platform,
            viewer_id,
        } => (platform.as_str(), viewer_id),
        UserGlobalViewer::Login(login) => (PROVISIONAL_PLATFORM, login),
    }
}

async fn upsert<'e, E>(
    executor: E,
    key: &UserGlobalKey,
    value: &Variant,
) -> Result<(), StorageError>
where
    E: sqlx::SqliteExecutor<'e>,
{
    let value_json = serde_json::to_string(value).map_err(StorageError::Serialization)?;
    let type_tag = value.type_tag().to_string();
    let now_ms = epoch_ms_now();
    let (platform, user_id) = stored_viewer(&key.viewer);
    let unmapped_since = match key.viewer {
        UserGlobalViewer::Platform { .. } => None,
        UserGlobalViewer::Login(_) => Some(now_ms),
    };

    sqlx::query(
        "INSERT INTO user_globals \
             (broadcaster_id, platform, user_id, name, value, type_tag, last_modified, unmapped_since) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(broadcaster_id, platform, user_id, name) DO UPDATE SET \
             value         = excluded.value, \
             type_tag      = excluded.type_tag, \
             last_modified = excluded.last_modified",
    )
    .bind(&key.broadcaster_id)
    .bind(platform)
    .bind(user_id)
    .bind(&key.name)
    .bind(&value_json)
    .bind(&type_tag)
    .bind(now_ms)
    .bind(unmapped_since)
    .execute(executor)
    .await
    .map_err(SqliteStorageError::Sqlx)?;

    Ok(())
}

async fn stored_value<'e, E>(
    executor: E,
    key: &UserGlobalKey,
) -> Result<Option<Variant>, StorageError>
where
    E: sqlx::SqliteExecutor<'e>,
{
    let (platform, user_id) = stored_viewer(&key.viewer);
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT value FROM user_globals \
         WHERE broadcaster_id = ? AND platform = ? AND user_id = ? AND name = ?",
    )
    .bind(&key.broadcaster_id)
    .bind(platform)
    .bind(user_id)
    .bind(&key.name)
    .fetch_optional(executor)
    .await
    .map_err(SqliteStorageError::Sqlx)?;

    row.map(|(value_json,)| {
        serde_json::from_str::<Variant>(&value_json)
            .map_err(|e| SqliteStorageError::Decode(format!("variant decode: {e}")).into())
    })
    .transpose()
}

#[async_trait]
impl UserGlobalsRepo for SqliteUserGlobalsRepo {
    async fn get(&self, key: &UserGlobalKey) -> Result<Option<Variant>, StorageError> {
        stored_value(self.db.reader(), key).await
    }

    async fn set(&self, key: &UserGlobalKey, value: Variant) -> Result<(), StorageError> {
        upsert(self.db.writer(), key, &value).await
    }

    async fn delete(&self, key: &UserGlobalKey) -> Result<bool, StorageError> {
        let (platform, user_id) = stored_viewer(&key.viewer);
        let result = sqlx::query(
            "DELETE FROM user_globals \
             WHERE broadcaster_id = ? AND platform = ? AND user_id = ? AND name = ?",
        )
        .bind(&key.broadcaster_id)
        .bind(platform)
        .bind(user_id)
        .bind(&key.name)
        .execute(self.db.writer())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        Ok(result.rows_affected() > 0)
    }

    async fn list_for_user(
        &self,
        broadcaster_id: &str,
        user_id: &str,
    ) -> Result<Vec<UserGlobalEntry>, StorageError> {
        let rows: Vec<UserGlobalRow> = sqlx::query_as(concat!(
            "SELECT ",
            user_global_columns!(),
            " \
             FROM user_globals \
             WHERE broadcaster_id = ? AND user_id = ? \
             ORDER BY name, platform"
        ))
        .bind(broadcaster_id)
        .bind(user_id)
        .fetch_all(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        decode_rows(rows)
    }

    async fn list_for_broadcaster(
        &self,
        broadcaster_id: &str,
    ) -> Result<Vec<UserGlobalEntry>, StorageError> {
        let rows: Vec<UserGlobalRow> = sqlx::query_as(concat!(
            "SELECT ",
            user_global_columns!(),
            " \
             FROM user_globals \
             WHERE broadcaster_id = ? \
             ORDER BY platform, user_id, name"
        ))
        .bind(broadcaster_id)
        .fetch_all(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        decode_rows(rows)
    }

    async fn incr(&self, key: &UserGlobalKey, amount: i64) -> Result<Variant, StorageError> {
        let mut tx = self
            .db
            .writer()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(SqliteStorageError::Sqlx)?;

        let current = stored_value(&mut *tx, key).await?;
        let next = incremented(&key.name, current, amount)?;
        upsert(&mut *tx, key, &next).await?;

        tx.commit().await.map_err(SqliteStorageError::Sqlx)?;
        Ok(next)
    }

    async fn find_viewer(
        &self,
        login: &str,
        platform: Option<PlatformId>,
    ) -> Result<Option<(PlatformId, String)>, StorageError> {
        if platform.is_some_and(|platform| !platform.issues_unique_logins()) {
            return Ok(None);
        }
        let holders = login_holders(self.db.reader(), login).await?;
        if let Some(preferred) = platform {
            let mut on_preferred = holders.iter().filter(|(found, _)| *found == preferred);
            match (on_preferred.next(), on_preferred.next()) {
                (Some(only), None) => return Ok(Some(only.clone())),
                (Some(_), Some(_)) => return Ok(None),
                _ => {}
            }
        }
        Ok(match holders.as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        })
    }

    async fn adopt_login(
        &self,
        platform: PlatformId,
        viewer_id: &str,
        login: &str,
    ) -> Result<u64, StorageError> {
        if !platform.issues_unique_logins()
            || !login_has_provisional(self.db.reader(), login).await?
        {
            return Ok(0);
        }
        let mut tx = self
            .db
            .writer()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        if !login_held_only_by(&mut tx, login, platform, viewer_id).await? {
            return Ok(0);
        }
        let adopted = adopt_user_globals(&mut tx, platform, viewer_id, login).await?;
        tx.commit().await.map_err(SqliteStorageError::Sqlx)?;
        Ok(adopted)
    }
}

#[derive(sqlx::FromRow)]
struct UserGlobalRow {
    broadcaster_id: String,
    platform: String,
    user_id: String,
    name: String,
    value: String,
    last_modified: i64,
}

fn decode_platform(label: &str) -> Result<Option<PlatformId>, SqliteStorageError> {
    if label == PROVISIONAL_PLATFORM {
        return Ok(None);
    }
    PlatformId::from_canonical(label).map(Some).ok_or_else(|| {
        SqliteStorageError::Decode(format!("unknown user global platform '{label}'"))
    })
}

fn decode_rows(rows: Vec<UserGlobalRow>) -> Result<Vec<UserGlobalEntry>, StorageError> {
    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        let value: Variant = serde_json::from_str(&row.value).map_err(|e| {
            SqliteStorageError::Decode(format!("variant decode for '{}': {e}", row.name))
        })?;
        let last_modified = from_epoch_ms(row.last_modified)?;
        entries.push(UserGlobalEntry {
            broadcaster_id: row.broadcaster_id,
            platform: decode_platform(&row.platform)?,
            user_id: row.user_id,
            name: row.name,
            value,
            last_modified,
        });
    }
    Ok(entries)
}
