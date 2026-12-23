use async_trait::async_trait;
use forge_types::PlatformId;

use crate::StorageError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealtimeConnection {
    Pusher { app_key: String, cluster: String },
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait RealtimeConnectionRepo: Send + Sync {
    async fn get(&self, platform: PlatformId) -> Result<Option<RealtimeConnection>, StorageError>;

    async fn replace(
        &self,
        platform: PlatformId,
        connection: &RealtimeConnection,
    ) -> Result<(), StorageError>;
}
