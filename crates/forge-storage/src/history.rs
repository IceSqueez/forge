use std::collections::HashMap;

use async_trait::async_trait;
use forge_types::{ActionId, ExecutionContext};
use time::OffsetDateTime;

use crate::settings::core_settings;
use crate::{
    MAX_EVENT_LOG_RETENTION_DAYS, SettingsRepo, StorageError, event_log_retention_days,
    read_stored_setting, write_setting,
};

pub const MIN_ACTION_HISTORY_RETENTION_DAYS: u32 = 7;
pub const MAX_ACTION_HISTORY_RETENTION_DAYS: u32 = MAX_EVENT_LOG_RETENTION_DAYS;

pub async fn action_history_retention_days(repo: &dyn SettingsRepo) -> Result<u32, StorageError> {
    let days = match read_stored_setting(repo, &core_settings::ACTION_HISTORY_RETENTION_DAYS).await
    {
        Ok(Some(days)) => days,
        Ok(None) | Err(StorageError::UndecodableSetting { .. }) => {
            event_log_retention_days(repo).await?
        }
        Err(error) => return Err(error),
    };
    Ok(clamp_action_history_retention_days(days))
}

pub async fn set_action_history_retention_days(
    repo: &dyn SettingsRepo,
    days: u32,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::ACTION_HISTORY_RETENTION_DAYS, &days).await
}

pub fn clamp_action_history_retention_days(days: u32) -> u32 {
    days.clamp(
        MIN_ACTION_HISTORY_RETENTION_DAYS,
        MAX_ACTION_HISTORY_RETENTION_DAYS,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionStats {
    pub runs_24h: u32,
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait HistoryRepo: Send + Sync {
    async fn save_batch(&self, contexts: &[ExecutionContext]) -> Result<(), StorageError>;
    async fn recent_for_action(
        &self,
        action_id: ActionId,
        limit: u32,
    ) -> Result<Vec<ExecutionContext>, StorageError>;
    async fn recent_for_builtin(
        &self,
        builtin_id: &str,
        limit: u32,
    ) -> Result<Vec<ExecutionContext>, StorageError>;
    async fn recent(&self, limit: u32) -> Result<Vec<ExecutionContext>, StorageError>;
    async fn stats_summary(
        &self,
        since: OffsetDateTime,
    ) -> Result<HashMap<ActionId, ActionStats>, StorageError>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::set_event_log_retention_days;
    use crate::test_support::MemorySettings;

    async fn read_back(history_raw: Option<&str>, event_log_days: u32) -> u32 {
        let repo = MemorySettings::new();
        if let Some(raw) = history_raw {
            repo.seed_raw(&core_settings::ACTION_HISTORY_RETENTION_DAYS, raw);
        }
        set_event_log_retention_days(&repo, event_log_days)
            .await
            .unwrap();
        action_history_retention_days(&repo).await.unwrap()
    }

    mod action_history_retention_days {
        use super::*;

        #[rstest]
        #[case::below_min("6", 7)]
        #[case::at_min("7", 7)]
        #[case::at_max("30", 30)]
        #[case::above_max("31", 30)]
        #[tokio::test]
        async fn reads_stored_value_clamped(#[case] raw: &str, #[case] expected: u32) {
            assert_eq!(read_back(Some(raw), 1).await, expected);
        }

        #[rstest]
        #[case::unset(None)]
        #[case::unparsable(Some("abc"))]
        #[tokio::test]
        async fn follows_event_log_retention_when_unreadable(#[case] raw: Option<&str>) {
            assert_eq!(read_back(raw, 20).await, 20);
        }

        #[tokio::test]
        async fn clamps_event_log_fallback_to_min() {
            assert_eq!(read_back(None, 3).await, MIN_ACTION_HISTORY_RETENTION_DAYS);
        }
    }

    mod set_action_history_retention_days {
        use super::*;

        #[rstest]
        #[case::below_min(6, "7")]
        #[case::at_min(7, "7")]
        #[case::at_max(30, "30")]
        #[case::above_max(31, "30")]
        #[tokio::test]
        async fn stores_clamped_value(#[case] days: u32, #[case] stored: &str) {
            let repo = MemorySettings::new();

            set_action_history_retention_days(&repo, days)
                .await
                .unwrap();

            assert_eq!(
                repo.row(core_settings::ACTION_HISTORY_RETENTION_DAYS.name())
                    .map(|row| row.value)
                    .as_deref(),
                Some(stored)
            );
        }
    }
}
