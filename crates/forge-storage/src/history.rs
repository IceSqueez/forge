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
    pub last_ran_at: OffsetDateTime,
    pub runs_24h: u32,
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait HistoryRepo: Send + Sync {
    async fn save(&self, ctx: &ExecutionContext) -> Result<(), StorageError>;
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
    use super::*;
    use crate::set_event_log_retention_days;
    use crate::test_support::MemorySettings;

    async fn read_back(history_raw: Option<&str>, event_log_days: Option<u32>) -> u32 {
        let repo = MemorySettings::new();
        if let Some(raw) = history_raw {
            repo.seed_raw(&core_settings::ACTION_HISTORY_RETENTION_DAYS, raw);
        }
        if let Some(days) = event_log_days {
            set_event_log_retention_days(&repo, days).await.unwrap();
        }
        action_history_retention_days(&repo).await.unwrap()
    }

    #[tokio::test]
    async fn a_stored_action_history_retention_reads_clamped_to_seven_through_30_days() {
        for (raw, expected) in [
            ("0", 7),
            ("6", 7),
            ("7", 7),
            ("8", 8),
            ("29", 29),
            ("30", 30),
            ("31", 30),
            ("365", 30),
            ("4294967295", 30),
            (" 20 ", 20),
        ] {
            assert_eq!(
                read_back(Some(raw), Some(1)).await,
                expected,
                "stored {raw:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_unset_or_unparsable_action_history_retention_follows_the_event_log_retention_clamped()
     {
        for (raw, event_log_days, expected) in [
            (None, None, 7),
            (None, Some(3), 7),
            (None, Some(20), 20),
            (None, Some(30), 30),
            (None, Some(365), 30),
            (Some(""), Some(20), 20),
            (Some("abc"), Some(20), 20),
            (Some("-5"), Some(3), 7),
            (Some("1.5"), Some(20), 20),
        ] {
            assert_eq!(
                read_back(raw, event_log_days).await,
                expected,
                "stored {raw:?}, event log {event_log_days:?}"
            );
        }
    }

    #[tokio::test]
    async fn setting_the_action_history_retention_stores_the_clamped_value() {
        let mut stored = Vec::new();
        for days in [0, 6, 7, 30, 31, 365] {
            let repo = MemorySettings::new();
            set_action_history_retention_days(&repo, days)
                .await
                .unwrap();
            stored.push(
                repo.row(core_settings::ACTION_HISTORY_RETENTION_DAYS.name())
                    .map(|row| row.value),
            );
        }

        assert_eq!(
            stored,
            ["7", "7", "7", "30", "30", "30"]
                .map(|v| Some(v.to_owned()))
                .to_vec()
        );
    }
}
