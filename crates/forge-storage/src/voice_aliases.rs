use async_trait::async_trait;

use forge_speech_types::{AliasId, AssignmentStrategy, IgnoreProfile, VoiceAlias};

use crate::StorageError;

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait VoiceAliasRepo: Send + Sync {
    async fn list(&self) -> Result<Vec<VoiceAlias>, StorageError>;
    async fn list_portable(&self) -> Result<Vec<VoiceAlias>, StorageError> {
        Err(StorageError::Connection {
            reason: "this backend cannot list portable voice aliases".to_owned(),
        })
    }
    async fn upsert(&self, alias: &VoiceAlias) -> Result<VoiceAlias, StorageError>;
    async fn delete(&self, id: &AliasId) -> Result<(), StorageError>;
    async fn find_by_alias_key(&self, alias_key: &str) -> Result<Option<VoiceAlias>, StorageError>;
    async fn get_strategy(&self) -> Result<AssignmentStrategy, StorageError>;
    async fn set_strategy(&self, strategy: &AssignmentStrategy) -> Result<(), StorageError>;
    async fn get_ignore_profile(&self) -> Result<IgnoreProfile, StorageError>;
    async fn set_ignore_profile(&self, profile: &IgnoreProfile) -> Result<(), StorageError>;
}
