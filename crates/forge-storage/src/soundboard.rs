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
    ) -> Result<(), StorageError>;

    async fn delete_with_sources(
        &self,
        id: ClipId,
        media: Arc<dyn MediaRepo>,
    ) -> Result<bool, StorageError>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod is_local_clip_path {
        use super::*;

        #[cfg(unix)]
        #[rstest]
        #[case::absolute("/home/streamer/sounds/horn.wav")]
        #[case::relative("sounds/horn.wav")]
        fn accepts_unix_path(#[case] path: &str) {
            assert!(is_local_clip_path(Path::new(path)));
        }

        #[cfg(windows)]
        #[rstest]
        #[case::drive(r"C:\sounds\horn.wav")]
        #[case::verbatim_drive(r"\\?\C:\sounds\horn.wav")]
        fn accepts_windows_drive_path(#[case] path: &str) {
            assert!(is_local_clip_path(Path::new(path)));
        }

        #[cfg(windows)]
        #[rstest]
        #[case::unc(r"\\server\share\horn.wav")]
        #[case::verbatim_unc(r"\\?\UNC\server\share\horn.wav")]
        #[case::device(r"\\.\C:\sounds\horn.wav")]
        #[case::volume_guid(r"\\?\Volume{0}\horn.wav")]
        #[case::nt_object(r"\??\C:\sounds\horn.wav")]
        #[case::rooted(r"\sounds\horn.wav")]
        #[case::relative(r"sounds\horn.wav")]
        fn rejects_windows_non_drive_path(#[case] path: &str) {
            assert!(!is_local_clip_path(Path::new(path)));
        }
    }
}
