use forge_storage::{MediaRefusal, StorageError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SoundboardError {
    #[error("clip `{0}` not found")]
    ClipNotFound(String),

    #[error("source file for `{0}` is missing")]
    SourceMissing(String),

    #[error("source file for `{0}` is not a local path")]
    SourceNotLocal(String),

    #[error("import refused: {0}")]
    ImportRefused(MediaRefusal),

    #[error("audio backend error: {0}")]
    Audio(#[from] forge_audio::AudioError),

    #[error("{0}")]
    MasterVolumeNotSaved(StorageError),

    #[error("storage error: {0}")]
    Storage(#[from] StorageError),

    #[error("blocking task panicked")]
    TaskFailed,
}
