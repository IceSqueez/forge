use forge_storage::StorageError;
use forge_types::EventId;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BusError {
    #[error(transparent)]
    Storage(#[from] StorageError),

    #[error("event {0} not found in ring or persistent log")]
    EventNotFound(EventId),
}
