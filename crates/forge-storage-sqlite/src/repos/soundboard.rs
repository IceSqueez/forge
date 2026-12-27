use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use forge_storage::{
    MediaBlobId, MediaReferrerKind, MediaRepo, SoundboardClipsRepo, StorageError, StoredClip,
    clip_source_referrer,
};
use forge_types::{ClipId, OutputDevice};

use crate::codec::epoch::{from_epoch_ms, to_epoch_ms};
use crate::codec::wire_label::parse_label;
use crate::error::SqliteStorageError;
use crate::pool::SqlitePools;
use crate::repos::media::{release_all_references, retain_reference};
use crate::repos::media_orphans::{MediaFiles, ReleasedBlobs};

fn parse_clip_id(s: &str) -> Result<ClipId, StorageError> {
    parse_label(s).map_err(|e| {
        StorageError::from(SqliteStorageError::Decode(format!(
            "invalid clip id `{s}`: {e}"
        )))
    })
}

pub(crate) struct SqliteSoundboardClipsRepo {
    db: SqlitePools,
    files: MediaFiles,
}

impl SqliteSoundboardClipsRepo {
    pub(crate) fn new(db: SqlitePools, files: MediaFiles) -> Self {
        Self { db, files }
    }
}

#[derive(sqlx::FromRow)]
struct ClipRow {
    id: String,
    name: String,
    file_path: String,
    volume: f64,
    output_device: String,
    hotkey: Option<String>,
    created_at: i64,
    category: String,
    loop_playback: bool,
    duration_secs: Option<f64>,
    builtin_id: Option<String>,
}

#[async_trait]
impl SoundboardClipsRepo for SqliteSoundboardClipsRepo {
    async fn list(&self) -> Result<Vec<StoredClip>, StorageError> {
        let rows: Vec<ClipRow> = sqlx::query_as(
            "SELECT id, name, file_path, volume, output_device, hotkey, created_at,
                    category, loop_playback, duration_secs, builtin_id
             FROM soundboard_clips ORDER BY name COLLATE NOCASE",
        )
        .fetch_all(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        rows.into_iter().map(row_to_clip).collect()
    }

    async fn get(&self, id: ClipId) -> Result<Option<StoredClip>, StorageError> {
        let id_str = id.to_string();
        let row: Option<ClipRow> = sqlx::query_as(
            "SELECT id, name, file_path, volume, output_device, hotkey, created_at,
                    category, loop_playback, duration_secs, builtin_id
             FROM soundboard_clips WHERE id = ?",
        )
        .bind(&id_str)
        .fetch_optional(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        row.map(row_to_clip).transpose()
    }

    async fn save(&self, clip: &StoredClip) -> Result<(), StorageError> {
        upsert_clip(self.db.writer(), clip).await
    }

    async fn delete(&self, id: ClipId) -> Result<bool, StorageError> {
        delete_clip(self.db.writer(), id).await
    }

    async fn save_with_source(
        &self,
        clip: &StoredClip,
        source: &MediaBlobId,
        _media: Arc<dyn MediaRepo>,
    ) -> Result<(), StorageError> {
        let mut tx = self
            .db
            .writer()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        upsert_clip(&mut *tx, clip).await?;
        let mut released = ReleasedBlobs::default();
        retain_reference(
            &mut tx,
            &clip_source_referrer(clip.id),
            source,
            &mut released,
        )
        .await?;
        self.files.commit(tx, released).await
    }

    async fn delete_with_sources(
        &self,
        id: ClipId,
        _media: Arc<dyn MediaRepo>,
    ) -> Result<bool, StorageError> {
        let mut tx = self
            .db
            .writer()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        let mut released = ReleasedBlobs::default();
        release_all_references(
            &mut tx,
            MediaReferrerKind::SoundboardClip,
            &id.to_string(),
            &mut released,
        )
        .await?;
        let deleted = delete_clip(&mut *tx, id).await?;
        self.files.commit(tx, released).await?;
        Ok(deleted)
    }
}

pub(crate) async fn upsert_clip<'e>(
    executor: impl sqlx::SqliteExecutor<'e>,
    clip: &StoredClip,
) -> Result<(), StorageError> {
    let id_str = clip.id.to_string();
    let path_str = clip
        .file_path
        .to_str()
        .ok_or_else(|| StorageError::ValidationFailed {
            field: "file_path".to_owned(),
            reason: "the path is not valid UTF-8".to_owned(),
        })?
        .to_string();
    let device_json =
        serde_json::to_string(&clip.output_device).map_err(StorageError::Serialization)?;
    let created_ms = to_epoch_ms(clip.created_at);
    let duration_secs = clip.duration_secs.map(f64::from);

    sqlx::query(
        "INSERT INTO soundboard_clips
            (id, name, file_path, volume, output_device, hotkey, created_at,
             category, loop_playback, duration_secs, builtin_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            file_path = excluded.file_path,
            volume = excluded.volume,
            output_device = excluded.output_device,
            hotkey = excluded.hotkey,
            category = excluded.category,
            loop_playback = excluded.loop_playback,
            duration_secs = excluded.duration_secs,
            builtin_id = excluded.builtin_id",
    )
    .bind(&id_str)
    .bind(&clip.name)
    .bind(&path_str)
    .bind(f64::from(clip.volume))
    .bind(&device_json)
    .bind(clip.hotkey.as_deref())
    .bind(created_ms)
    .bind(&clip.category)
    .bind(clip.loop_playback)
    .bind(duration_secs)
    .bind(clip.builtin_id.as_deref())
    .execute(executor)
    .await
    .map_err(SqliteStorageError::Sqlx)?;

    Ok(())
}

pub(crate) async fn delete_clip<'e>(
    executor: impl sqlx::SqliteExecutor<'e>,
    id: ClipId,
) -> Result<bool, StorageError> {
    let result = sqlx::query("DELETE FROM soundboard_clips WHERE id = ?")
        .bind(id.to_string())
        .execute(executor)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    Ok(result.rows_affected() > 0)
}

fn row_to_clip(row: ClipRow) -> Result<StoredClip, StorageError> {
    let id = parse_clip_id(&row.id)?;
    let output_device: OutputDevice = serde_json::from_str(&row.output_device).map_err(|e| {
        StorageError::from(SqliteStorageError::Decode(format!(
            "invalid output_device json: {e}"
        )))
    })?;
    let created_at = from_epoch_ms(row.created_at)?;
    Ok(StoredClip {
        id,
        name: row.name,
        file_path: PathBuf::from(row.file_path),
        volume: row.volume as f32,
        output_device,
        hotkey: row.hotkey,
        created_at,
        category: row.category,
        loop_playback: row.loop_playback,
        duration_secs: row.duration_secs.map(|d| d as f32),
        builtin_id: row.builtin_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqliteBackend;
    use crate::test_support::{Sandboxed, sandboxed_file_backend};
    use forge_types::OutputDevice;
    use time::OffsetDateTime;

    async fn open() -> Sandboxed<SqliteBackend> {
        sandboxed_file_backend([0xab; 32]).await
    }

    fn sample_clip() -> StoredClip {
        StoredClip {
            id: ClipId::new(),
            name: "Air horn".to_string(),
            file_path: PathBuf::from("/tmp/airhorn.wav"),
            volume: 0.8,
            output_device: OutputDevice::ByName {
                name: "Speakers".to_string(),
            },
            hotkey: Some("Ctrl+1".to_string()),
            created_at: OffsetDateTime::UNIX_EPOCH
                + time::Duration::milliseconds(1_700_000_000_123),
            category: "memes".to_string(),
            loop_playback: true,
            duration_secs: Some(1.5),
            builtin_id: Some("airhorn".to_string()),
        }
    }

    mod save {
        use super::*;

        #[tokio::test]
        async fn round_trips_every_field() {
            let backend = open().await;
            let clip = sample_clip();
            let repo = backend.soundboard_clips_repo_impl();

            repo.save(&clip).await.unwrap();

            assert_eq!(repo.get(clip.id).await.unwrap(), Some(clip));
        }

        #[tokio::test]
        async fn replaces_existing_row() {
            let backend = open().await;
            let repo = backend.soundboard_clips_repo_impl();
            let mut clip = sample_clip();
            repo.save(&clip).await.unwrap();
            clip.name = "Renamed".to_string();
            clip.volume = 0.25;

            repo.save(&clip).await.unwrap();

            assert_eq!(repo.list().await.unwrap(), vec![clip]);
        }
    }

    mod list {
        use super::*;

        #[tokio::test]
        async fn sorts_by_name_ignoring_case() {
            let backend = open().await;
            let repo = backend.soundboard_clips_repo_impl();
            for name in ["zebra", "Apple", "mango"] {
                let mut clip = sample_clip();
                clip.id = ClipId::new();
                clip.name = name.to_string();
                repo.save(&clip).await.unwrap();
            }

            let listed = repo.list().await.unwrap();

            let names: Vec<&str> = listed.iter().map(|c| c.name.as_str()).collect();
            assert_eq!(names, ["Apple", "mango", "zebra"]);
        }
    }

    mod delete {
        use super::*;

        #[tokio::test]
        async fn returns_true_when_clip_exists() {
            let backend = open().await;
            let repo = backend.soundboard_clips_repo_impl();
            let clip = sample_clip();
            repo.save(&clip).await.unwrap();

            assert!(repo.delete(clip.id).await.unwrap());
        }

        #[tokio::test]
        async fn returns_false_when_clip_is_missing() {
            let backend = open().await;
            let repo = backend.soundboard_clips_repo_impl();

            assert!(!repo.delete(ClipId::new()).await.unwrap());
        }
    }
}
