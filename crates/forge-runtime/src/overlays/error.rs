use forge_overlay::OverlayError;
use forge_storage::{OverlayId, StorageError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OverlayDeliveryError {
    #[error(transparent)]
    Storage(#[from] StorageError),

    #[error(transparent)]
    Overlay(#[from] OverlayError),

    #[error("no overlay is stored as '{0}'")]
    UnknownOverlay(OverlayId),

    #[error("overlay '{id}' needs an overlay type this build does not carry: {kind_id}")]
    UnavailableOverlayKind { id: OverlayId, kind_id: String },

    #[error("overlay file work did not finish")]
    FileWorkInterrupted,

    #[error("overlay '{id}' already has {capacity} shows waiting, so this one was not queued")]
    ShowQueueFull { id: OverlayId, capacity: usize },

    #[error("overlay '{0}' shows a latest value and takes no content from actions")]
    SlotBound(OverlayId),

    #[error("unknown latest slot '{0}'")]
    UnknownLatestSlot(String),
}
