use forge_storage::CatalogRevision;
use time::OffsetDateTime;

use crate::codec::epoch::to_epoch_ms;
use crate::error::SqliteStorageError;
use crate::pool::SqlitePools;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlatformStore {
    ChatHistory,
    Viewers,
    BanLedger,
    LatestValues,
    FollowKnowledge,
    EventLog,
    ActionHistory,
    ScheduledRuns,
}

impl PlatformStore {
    pub(crate) const ALL: [Self; 8] = [
        Self::ChatHistory,
        Self::Viewers,
        Self::BanLedger,
        Self::LatestValues,
        Self::FollowKnowledge,
        Self::EventLog,
        Self::ActionHistory,
        Self::ScheduledRuns,
    ];

    pub(crate) fn table(self) -> &'static str {
        match self {
            Self::ChatHistory => "chat_history",
            Self::Viewers => "viewers",
            Self::BanLedger => "ban_ledger",
            Self::LatestValues => "latest_values",
            Self::FollowKnowledge => "follow_knowledge",
            Self::EventLog => "event_log",
            Self::ActionHistory => "action_history",
            Self::ScheduledRuns => "scheduled_runs",
        }
    }

    fn delete_chunk_older_than(self) -> &'static str {
        match self {
            Self::ChatHistory => {
                "DELETE FROM chat_history WHERE seq IN (
                     SELECT seq FROM chat_history WHERE received_at < ?1 LIMIT ?2
                 )"
            }
            Self::Viewers => {
                "DELETE FROM viewers WHERE rowid IN (
                     SELECT rowid FROM viewers WHERE last_seen_at < ?1 LIMIT ?2
                 )"
            }
            Self::BanLedger => {
                "DELETE FROM ban_ledger WHERE (platform, channel_id, viewer_id) IN (
                     SELECT platform, channel_id, viewer_id FROM ban_ledger
                     WHERE last_reported_at < ?1 LIMIT ?2
                 )"
            }
            Self::LatestValues => {
                "DELETE FROM latest_values WHERE (slot, platform) IN (
                     SELECT slot, platform FROM latest_values WHERE occurred_at < ?1 LIMIT ?2
                 )"
            }
            Self::FollowKnowledge => {
                "DELETE FROM follow_knowledge WHERE rowid IN (
                     SELECT rowid FROM follow_knowledge WHERE observed_at < ?1 LIMIT ?2
                 )"
            }
            Self::EventLog => {
                "DELETE FROM event_log WHERE rowid IN (
                     SELECT rowid FROM event_log
                     WHERE timestamp < ?1 AND data_origin <> 'local' LIMIT ?2
                 )"
            }
            Self::ActionHistory => {
                "DELETE FROM action_history WHERE rowid IN (
                     SELECT rowid FROM action_history
                     WHERE started_at < ?1 AND data_origin <> 'local' LIMIT ?2
                 )"
            }
            Self::ScheduledRuns => {
                "DELETE FROM scheduled_runs WHERE rowid IN (
                     SELECT rowid FROM scheduled_runs
                     WHERE scheduled_at < ?1 AND data_origin <> 'local' LIMIT ?2
                 )"
            }
        }
    }
}

pub(crate) struct PlatformAgeOut {
    db: SqlitePools,
    scheduled_run_revision: CatalogRevision,
}

impl PlatformAgeOut {
    pub(crate) fn new(db: SqlitePools, scheduled_run_revision: CatalogRevision) -> Self {
        Self {
            db,
            scheduled_run_revision,
        }
    }

    pub(crate) async fn prune_chunk_before(
        &self,
        store: PlatformStore,
        cutoff: OffsetDateTime,
        max_rows: u32,
    ) -> Result<u64, SqliteStorageError> {
        let removed = sqlx::query(store.delete_chunk_older_than())
            .bind(to_epoch_ms(cutoff))
            .bind(i64::from(max_rows))
            .execute(self.db.writer())
            .await?
            .rows_affected();
        if store == PlatformStore::ScheduledRuns && removed > 0 {
            self.scheduled_run_revision.advance();
        }
        Ok(removed)
    }
}
