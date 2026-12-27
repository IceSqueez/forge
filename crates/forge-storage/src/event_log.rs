use std::sync::Arc;

use async_trait::async_trait;
use forge_events::Event;
use forge_types::EventId;

use crate::settings::core_settings;
use crate::settings::typed::{read_setting, write_setting};
use crate::{PLATFORM_DATA_RETENTION_DAYS, SettingsRepo, StorageError};

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait EventLogRepo: Send + Sync {
    async fn insert_batch(&self, events: &[Arc<Event>]) -> Result<(), StorageError>;

    async fn get(&self, id: EventId) -> Result<Option<Event>, StorageError>;

    async fn recent_since(
        &self,
        limit: usize,
        since: Option<EventId>,
    ) -> Result<Vec<Event>, StorageError>;

    async fn events_of_kinds_since(
        &self,
        kinds: &[String],
        since: time::OffsetDateTime,
    ) -> Result<Vec<Event>, StorageError>;
}

pub const DEFAULT_EVENT_LOG_RETENTION_DAYS: u32 = 7;
pub const MIN_EVENT_LOG_RETENTION_DAYS: u32 = 1;
pub const MAX_EVENT_LOG_RETENTION_DAYS: u32 = PLATFORM_DATA_RETENTION_DAYS;

pub async fn event_log_retention_days(repo: &dyn SettingsRepo) -> Result<u32, StorageError> {
    read_setting(repo, &core_settings::EVENT_LOG_RETENTION_DAYS).await
}

pub async fn set_event_log_retention_days(
    repo: &dyn SettingsRepo,
    days: u32,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::EVENT_LOG_RETENTION_DAYS, &days).await
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::settings::core_settings::EVENT_LOG_RETENTION_DAYS;
    use crate::test_support::MemorySettings;

    async fn stored_raw(raw: Option<&str>) -> u32 {
        let repo = MemorySettings::new();
        if let Some(raw) = raw {
            repo.seed_raw(&EVENT_LOG_RETENTION_DAYS, raw);
        }
        event_log_retention_days(&repo).await.unwrap()
    }

    mod event_log_retention_days {
        use super::*;

        #[rstest]
        #[case::below_min("0", 1)]
        #[case::above_max("31", 30)]
        #[tokio::test]
        async fn reads_stored_value_clamped(#[case] raw: &str, #[case] expected: u32) {
            assert_eq!(stored_raw(Some(raw)).await, expected);
        }

        #[rstest]
        #[case::unset(None)]
        #[case::unparsable(Some("abc"))]
        #[tokio::test]
        async fn defaults_to_seven_days_when_unreadable(#[case] raw: Option<&str>) {
            assert_eq!(stored_raw(raw).await, DEFAULT_EVENT_LOG_RETENTION_DAYS);
        }
    }

    mod set_event_log_retention_days {
        use super::*;

        #[rstest]
        #[case::below_min(0, "1")]
        #[case::above_max(31, "30")]
        #[tokio::test]
        async fn stores_clamped_value(#[case] days: u32, #[case] stored: &str) {
            let repo = MemorySettings::new();

            set_event_log_retention_days(&repo, days).await.unwrap();

            assert_eq!(
                repo.row(EVENT_LOG_RETENTION_DAYS.name())
                    .map(|row| row.value)
                    .as_deref(),
                Some(stored)
            );
        }
    }
}
