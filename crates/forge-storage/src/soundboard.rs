use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

use async_trait::async_trait;
use forge_types::{ClipId, OutputDevice};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::{MediaBlobId, MediaReferrer, MediaReferrerKind, MediaRepo, StorageError};

pub const CLIP_SOURCE_SLOT: &str = "source";

pub fn clip_source_referrer(clip_id: ClipId) -> MediaReferrer {
    MediaReferrer::new(
        MediaReferrerKind::SoundboardClip,
        clip_id.to_string(),
        CLIP_SOURCE_SLOT,
    )
}

pub fn is_local_clip_path(path: &Path) -> bool {
    match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        _ => !cfg!(windows),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredClip {
    pub id: ClipId,
    pub name: String,
    pub file_path: PathBuf,
    pub volume: f32,
    pub output_device: OutputDevice,
    pub hotkey: Option<String>,
    pub created_at: OffsetDateTime,
    pub category: String,
    pub loop_playback: bool,
    pub duration_secs: Option<f32>,
    pub builtin_id: Option<String>,
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait SoundboardClipsRepo: Send + Sync {
    async fn list(&self) -> Result<Vec<StoredClip>, StorageError>;
    async fn get(&self, id: ClipId) -> Result<Option<StoredClip>, StorageError>;
    async fn save(&self, clip: &StoredClip) -> Result<(), StorageError>;
    async fn delete(&self, id: ClipId) -> Result<bool, StorageError>;

    async fn save_with_source(
        &self,
        clip: &StoredClip,
        source: &MediaBlobId,
        media: Arc<dyn MediaRepo>,
    ) -> Result<(), StorageError> {
        self.save(clip).await?;
        media.retain(&clip_source_referrer(clip.id), source).await
    }

    async fn delete_with_sources(
        &self,
        id: ClipId,
        media: Arc<dyn MediaRepo>,
    ) -> Result<bool, StorageError> {
        media
            .release_all(MediaReferrerKind::SoundboardClip, &id.to_string())
            .await?;
        self.delete(id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn every_unix_path_is_local() {
        for path in ["/home/streamer/sounds/horn.wav", "sounds/horn.wav"] {
            assert!(is_local_clip_path(Path::new(path)), "{path}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_drive_letter_paths_are_local_on_windows() {
        for (path, local) in [
            (r"C:\sounds\horn.wav", true),
            (r"\\?\C:\sounds\horn.wav", true),
            (r"\\server\share\horn.wav", false),
            (r"\\?\UNC\server\share\horn.wav", false),
            (r"\\.\C:\sounds\horn.wav", false),
            (r"\\?\Volume{0}\horn.wav", false),
            (r"\??\C:\sounds\horn.wav", false),
            (r"\sounds\horn.wav", false),
            (r"sounds\horn.wav", false),
        ] {
            assert_eq!(is_local_clip_path(Path::new(path)), local, "{path}");
        }
    }
}
