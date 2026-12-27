use std::fmt;

use async_trait::async_trait;
use forge_types::PlatformId;
use forge_types::Redacted;
use forge_types::{UnifiedChatRow, UserRemoval};
use time::OffsetDateTime;

use crate::StorageError;

pub const AUTHORLESS_CHAT_HISTORY_RETAINED: usize = 2000;

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ChatAuthorKey {
    pub source: PlatformId,
    pub author_id: String,
}

impl fmt::Debug for ChatAuthorKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatAuthorKey")
            .field("source", &self.source)
            .field("author_id", &Redacted)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ChatModerationTarget {
    pub source: PlatformId,
    pub author_id: Option<String>,
    pub author_name: String,
}

impl fmt::Debug for ChatModerationTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatModerationTarget")
            .field("source", &self.source)
            .field("author_id", &self.author_id.as_ref().map(|_| Redacted))
            .field("author_name", &Redacted)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatAuthorTally {
    pub messages: u64,
    pub newest_at: Option<OffsetDateTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatHistoryCursor(pub i64);

#[derive(Clone, Default)]
pub struct ChatAuthorPage {
    pub tally: ChatAuthorTally,
    pub rows: Vec<UnifiedChatRow>,
    pub older: Option<ChatHistoryCursor>,
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait ChatHistoryRepo: Send + Sync {
    async fn append_batch(&self, rows: &[UnifiedChatRow]) -> Result<(), StorageError>;

    async fn list_recent(&self, limit: usize) -> Result<Vec<UnifiedChatRow>, StorageError>;

    async fn author_page(
        &self,
        author: &ChatAuthorKey,
        older_than: Option<ChatHistoryCursor>,
        limit: usize,
    ) -> Result<ChatAuthorPage, StorageError>;

    async fn author_tallies(
        &self,
        authors: &[ChatAuthorKey],
    ) -> Result<Vec<ChatAuthorTally>, StorageError>;

    async fn apply_retention(
        &self,
        authors: &[ChatAuthorKey],
        per_author: usize,
    ) -> Result<u64, StorageError>;

    async fn mark_message_deleted(
        &self,
        source: PlatformId,
        platform_msg_id: &str,
    ) -> Result<u64, StorageError>;

    async fn mark_user_messages_moderated(
        &self,
        target: &ChatModerationTarget,
        removal: UserRemoval,
    ) -> Result<u64, StorageError>;

    async fn clear_platform(&self, source: PlatformId) -> Result<u64, StorageError>;
}

#[cfg(test)]
mod tests {
    use forge_types::PlatformId;

    use super::ChatAuthorKey;

    mod chat_author_key_debug {
        use super::*;

        fn rendered() -> String {
            format!(
                "{:?}",
                ChatAuthorKey {
                    source: PlatformId::Kick,
                    author_id: "SENTINEL_VIEWER_ID".to_owned(),
                }
            )
        }

        #[test]
        fn omits_author_id() {
            assert!(!rendered().contains("SENTINEL"));
        }

        #[test]
        fn shows_source() {
            assert!(rendered().contains("Kick"));
        }
    }
}
