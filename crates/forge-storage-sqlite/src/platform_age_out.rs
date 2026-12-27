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
    ProvisionalUserGlobals,
    ProvisionalVoiceAliases,
}

impl PlatformStore {
    pub(crate) const ALL: [Self; 10] = [
        Self::ChatHistory,
        Self::Viewers,
        Self::BanLedger,
        Self::LatestValues,
        Self::FollowKnowledge,
        Self::EventLog,
        Self::ActionHistory,
        Self::ScheduledRuns,
        Self::ProvisionalUserGlobals,
        Self::ProvisionalVoiceAliases,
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
            Self::ProvisionalUserGlobals => "user_globals",
            Self::ProvisionalVoiceAliases => "voice_aliases",
        }
    }

    pub(crate) fn delete_every_row(self) -> &'static str {
        match self {
            Self::ChatHistory => "DELETE FROM chat_history",
            Self::Viewers => "DELETE FROM viewers",
            Self::BanLedger => "DELETE FROM ban_ledger",
            Self::LatestValues => "DELETE FROM latest_values",
            Self::FollowKnowledge => "DELETE FROM follow_knowledge",
            Self::EventLog => "DELETE FROM event_log WHERE data_origin <> 'local'",
            Self::ActionHistory => "DELETE FROM action_history WHERE data_origin <> 'local'",
            Self::ScheduledRuns => "DELETE FROM scheduled_runs WHERE data_origin <> 'local'",
            Self::ProvisionalUserGlobals => {
                "DELETE FROM user_globals WHERE unmapped_since IS NOT NULL"
            }
            Self::ProvisionalVoiceAliases => {
                "DELETE FROM voice_aliases WHERE unmapped_since IS NOT NULL"
            }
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
            Self::ProvisionalUserGlobals => {
                "DELETE FROM user_globals WHERE rowid IN (
                     SELECT rowid FROM user_globals WHERE unmapped_since < ?1 LIMIT ?2
                 )"
            }
            Self::ProvisionalVoiceAliases => {
                "DELETE FROM voice_aliases WHERE id IN (
                     SELECT id FROM voice_aliases WHERE unmapped_since < ?1 LIMIT ?2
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

    pub(crate) async fn prune_everything_before(
        &self,
        cutoff: OffsetDateTime,
        chunk_rows: u32,
    ) -> Result<u64, SqliteStorageError> {
        let mut removed = 0;
        for store in PlatformStore::ALL {
            loop {
                let chunk = self.prune_chunk_before(store, cutoff, chunk_rows).await?;
                removed += chunk;
                if chunk < u64::from(chunk_rows) {
                    break;
                }
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use forge_storage::{
        BanLedgerEntry, BanLedgerKey, BanLedgerRepo, BanOrigin, PLATFORM_DATA_RETENTION_DAYS,
    };
    use forge_types::PlatformId;
    use tempfile::TempDir;
    use time::Duration;

    use super::*;
    use crate::pool::connect_pools;
    use crate::repos::SqliteBanLedgerRepo;
    use crate::schema::migrations::apply as apply_migrations;

    const CHUNK_ROWS: u32 = 1_000;
    const ONE_MS: Duration = Duration::milliseconds(1);
    pub(crate) const LOCAL: &str = "local";
    const UNATTRIBUTED: &str = "unattributed";
    pub(crate) const ORIGIN_AWARE: [PlatformStore; 3] = [
        PlatformStore::EventLog,
        PlatformStore::ActionHistory,
        PlatformStore::ScheduledRuns,
    ];

    struct Fixture {
        age_out: PlatformAgeOut,
        pools: SqlitePools,
        revision: CatalogRevision,
        _root: TempDir,
    }

    async fn fixture() -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", root.path().join("forge.db").display());
        let pools = connect_pools(&url).await.unwrap();
        apply_migrations(pools.writer()).await.unwrap();
        let revision = CatalogRevision::new();
        Fixture {
            age_out: PlatformAgeOut::new(pools.clone(), revision.clone()),
            pools,
            revision,
            _root: root,
        }
    }

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap()
    }

    fn cutoff() -> OffsetDateTime {
        now() - Duration::days(i64::from(PLATFORM_DATA_RETENTION_DAYS))
    }

    pub(crate) struct Rows {
        pub(crate) count: i64,
        pub(crate) aged_at: OffsetDateTime,
        pub(crate) other_times_at: OffsetDateTime,
        pub(crate) origin: &'static str,
    }

    impl Rows {
        pub(crate) fn aged_at(aged_at: OffsetDateTime) -> Self {
            Self {
                count: 1,
                aged_at,
                other_times_at: aged_at,
                origin: UNATTRIBUTED,
            }
        }
    }

    fn insert_sql(store: PlatformStore) -> &'static str {
        match store {
            PlatformStore::ChatHistory => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO chat_history (id, event_id, source, received_at, author)
                 SELECT ?2 || i, ?2 || i, 'twitch', ?3, 'viewer' FROM n"
            }
            PlatformStore::Viewers => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
                 SELECT 'twitch', ?2 || i, 'viewer', ?4, ?3 FROM n"
            }
            PlatformStore::BanLedger => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO ban_ledger
                     (platform, channel_id, viewer_id, viewer_name, banned_at, origin, last_reported_at)
                 SELECT 'twitch', 'channel', ?2 || i, 'viewer', ?4, 'observed', ?3 FROM n"
            }
            PlatformStore::LatestValues => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO latest_values (slot, platform, payload, occurred_at, updated_at)
                 SELECT ?2 || i, 'twitch', '{}', ?3, ?4 FROM n"
            }
            PlatformStore::FollowKnowledge => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO follow_knowledge
                     (platform, viewer_id, status, observed_at, fresh_until)
                 SELECT 'twitch', ?2 || i, 'not_following', ?3, ?4 FROM n"
            }
            PlatformStore::EventLog => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO event_log (id, source, kind, timestamp, data_origin)
                 SELECT ?2 || i, 'twitch', 'chat.message', ?3, ?5 FROM n"
            }
            PlatformStore::ActionHistory => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO action_history
                     (action_id, started_at, duration_ms, outcome, context, data_origin)
                 SELECT ?2 || i, ?3, 0, 'success', '{}', ?5 FROM n"
            }
            PlatformStore::ScheduledRuns => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO scheduled_runs
                     (target_action_id, due_at, missed_policy, args, scheduled_at, label, data_origin)
                 SELECT ?2 || i, ?4, 'run_late_once', '{}', ?3, 'run', ?5 FROM n"
            }
            PlatformStore::ProvisionalUserGlobals => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO user_globals
                     (broadcaster_id, platform, user_id, name, value, type_tag, last_modified,
                      unmapped_since)
                 SELECT 'broadcaster', '', ?2 || i, 'points', '1', 'int', ?4, ?3 FROM n"
            }
            PlatformStore::ProvisionalVoiceAliases => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO voice_aliases (id, alias_key, engine_id, voice_id, unmapped_since)
                 SELECT ?2 || i, ?2 || i, 'piper', 'voice', ?3 FROM n"
            }
        }
    }

    fn count_sql(store: PlatformStore) -> &'static str {
        match store {
            PlatformStore::ChatHistory => "SELECT COUNT(*) FROM chat_history",
            PlatformStore::Viewers => "SELECT COUNT(*) FROM viewers",
            PlatformStore::BanLedger => "SELECT COUNT(*) FROM ban_ledger",
            PlatformStore::LatestValues => "SELECT COUNT(*) FROM latest_values",
            PlatformStore::FollowKnowledge => "SELECT COUNT(*) FROM follow_knowledge",
            PlatformStore::EventLog => "SELECT COUNT(*) FROM event_log",
            PlatformStore::ActionHistory => "SELECT COUNT(*) FROM action_history",
            PlatformStore::ScheduledRuns => "SELECT COUNT(*) FROM scheduled_runs",
            PlatformStore::ProvisionalUserGlobals => "SELECT COUNT(*) FROM user_globals",
            PlatformStore::ProvisionalVoiceAliases => "SELECT COUNT(*) FROM voice_aliases",
        }
    }

    fn origins_sql(store: PlatformStore) -> &'static str {
        match store {
            PlatformStore::EventLog => "SELECT data_origin FROM event_log",
            PlatformStore::ActionHistory => "SELECT data_origin FROM action_history",
            _ => "SELECT data_origin FROM scheduled_runs",
        }
    }

    pub(crate) async fn insert_rows(
        db: &sqlx::SqlitePool,
        store: PlatformStore,
        tag: &str,
        rows: Rows,
    ) {
        let query = sqlx::query(insert_sql(store))
            .bind(rows.count)
            .bind(tag)
            .bind(to_epoch_ms(rows.aged_at))
            .bind(to_epoch_ms(rows.other_times_at));
        let query = if ORIGIN_AWARE.contains(&store) {
            query.bind(rows.origin)
        } else {
            query
        };
        query.execute(db).await.unwrap();
    }

    pub(crate) async fn count_rows(db: &sqlx::SqlitePool, store: PlatformStore) -> i64 {
        sqlx::query_scalar(count_sql(store))
            .fetch_one(db)
            .await
            .unwrap()
    }

    impl Fixture {
        async fn insert(&self, store: PlatformStore, tag: &str, rows: Rows) {
            insert_rows(self.pools.writer(), store, tag, rows).await;
        }

        async fn count(&self, store: PlatformStore) -> i64 {
            count_rows(self.pools.writer(), store).await
        }

        async fn prune(&self, store: PlatformStore) -> u64 {
            self.age_out
                .prune_chunk_before(store, cutoff(), CHUNK_ROWS)
                .await
                .unwrap()
        }
    }

    mod prune_chunk_before {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::chat_history(PlatformStore::ChatHistory)]
        #[case::viewers(PlatformStore::Viewers)]
        #[case::ban_ledger(PlatformStore::BanLedger)]
        #[case::latest_values(PlatformStore::LatestValues)]
        #[case::follow_knowledge(PlatformStore::FollowKnowledge)]
        #[case::event_log(PlatformStore::EventLog)]
        #[case::action_history(PlatformStore::ActionHistory)]
        #[case::scheduled_runs(PlatformStore::ScheduledRuns)]
        #[case::provisional_user_globals(PlatformStore::ProvisionalUserGlobals)]
        #[case::provisional_voice_aliases(PlatformStore::ProvisionalVoiceAliases)]
        #[tokio::test]
        async fn drops_row_aged_past_window_despite_recent_other_times(
            #[case] store: PlatformStore,
        ) {
            let fx = fixture().await;
            fx.insert(
                store,
                "stale",
                Rows {
                    other_times_at: now(),
                    ..Rows::aged_at(cutoff() - ONE_MS)
                },
            )
            .await;

            fx.prune(store).await;

            assert_eq!(fx.count(store).await, 0);
        }

        #[rstest]
        #[case::chat_history(PlatformStore::ChatHistory)]
        #[case::viewers(PlatformStore::Viewers)]
        #[case::ban_ledger(PlatformStore::BanLedger)]
        #[case::latest_values(PlatformStore::LatestValues)]
        #[case::follow_knowledge(PlatformStore::FollowKnowledge)]
        #[case::event_log(PlatformStore::EventLog)]
        #[case::action_history(PlatformStore::ActionHistory)]
        #[case::scheduled_runs(PlatformStore::ScheduledRuns)]
        #[case::provisional_user_globals(PlatformStore::ProvisionalUserGlobals)]
        #[case::provisional_voice_aliases(PlatformStore::ProvisionalVoiceAliases)]
        #[tokio::test]
        async fn keeps_recent_row_despite_old_other_times(#[case] store: PlatformStore) {
            let fx = fixture().await;
            fx.insert(
                store,
                "recent",
                Rows {
                    other_times_at: cutoff() - Duration::days(1),
                    ..Rows::aged_at(now())
                },
            )
            .await;

            fx.prune(store).await;

            assert_eq!(fx.count(store).await, 1);
        }

        #[rstest]
        #[case::chat_history(PlatformStore::ChatHistory)]
        #[case::viewers(PlatformStore::Viewers)]
        #[case::ban_ledger(PlatformStore::BanLedger)]
        #[case::latest_values(PlatformStore::LatestValues)]
        #[case::follow_knowledge(PlatformStore::FollowKnowledge)]
        #[case::event_log(PlatformStore::EventLog)]
        #[case::action_history(PlatformStore::ActionHistory)]
        #[case::scheduled_runs(PlatformStore::ScheduledRuns)]
        #[case::provisional_user_globals(PlatformStore::ProvisionalUserGlobals)]
        #[case::provisional_voice_aliases(PlatformStore::ProvisionalVoiceAliases)]
        #[tokio::test]
        async fn keeps_row_aged_at_cutoff(#[case] store: PlatformStore) {
            let fx = fixture().await;
            fx.insert(store, "at", Rows::aged_at(cutoff())).await;

            fx.prune(store).await;

            assert_eq!(fx.count(store).await, 1);
        }

        #[rstest]
        #[case::chat_history(PlatformStore::ChatHistory)]
        #[case::viewers(PlatformStore::Viewers)]
        #[case::ban_ledger(PlatformStore::BanLedger)]
        #[case::latest_values(PlatformStore::LatestValues)]
        #[case::follow_knowledge(PlatformStore::FollowKnowledge)]
        #[case::event_log(PlatformStore::EventLog)]
        #[case::action_history(PlatformStore::ActionHistory)]
        #[case::scheduled_runs(PlatformStore::ScheduledRuns)]
        #[case::provisional_user_globals(PlatformStore::ProvisionalUserGlobals)]
        #[case::provisional_voice_aliases(PlatformStore::ProvisionalVoiceAliases)]
        #[tokio::test]
        async fn removes_at_most_row_budget_per_chunk(#[case] store: PlatformStore) {
            let fx = fixture().await;
            fx.insert(
                store,
                "stale",
                Rows {
                    count: i64::from(CHUNK_ROWS) + 1,
                    ..Rows::aged_at(cutoff() - ONE_MS)
                },
            )
            .await;

            let chunks = [
                fx.prune(store).await,
                fx.prune(store).await,
                fx.prune(store).await,
            ];

            assert_eq!(chunks, [u64::from(CHUNK_ROWS), 1, 0]);
        }

        #[rstest]
        #[case::event_log(PlatformStore::EventLog)]
        #[case::action_history(PlatformStore::ActionHistory)]
        #[case::scheduled_runs(PlatformStore::ScheduledRuns)]
        #[tokio::test]
        async fn keeps_only_local_origin_rows(#[case] store: PlatformStore) {
            let fx = fixture().await;
            for origin in [LOCAL, UNATTRIBUTED, "kick"] {
                fx.insert(
                    store,
                    origin,
                    Rows {
                        origin,
                        ..Rows::aged_at(cutoff() - Duration::days(1))
                    },
                )
                .await;
            }

            fx.prune(store).await;

            let survivors: Vec<String> = sqlx::query_scalar(origins_sql(store))
                .fetch_all(fx.pools.writer())
                .await
                .unwrap();
            assert_eq!(survivors, [LOCAL]);
        }

        #[tokio::test]
        async fn keeps_only_id_keyed_user_global() {
            let fx = fixture().await;
            sqlx::query(
                "INSERT INTO user_globals
                     (broadcaster_id, platform, user_id, name, value, type_tag, last_modified,
                      unmapped_since)
                 VALUES ('broadcaster', 'twitch', '123', 'points', '1', 'int', ?1, NULL),
                        ('broadcaster', '', 'login', 'points', '1', 'int', ?1, ?1)",
            )
            .bind(to_epoch_ms(cutoff() - Duration::days(1)))
            .execute(fx.pools.writer())
            .await
            .unwrap();

            fx.prune(PlatformStore::ProvisionalUserGlobals).await;

            let globals: Vec<String> = sqlx::query_scalar("SELECT platform FROM user_globals")
                .fetch_all(fx.pools.writer())
                .await
                .unwrap();
            assert_eq!(globals, ["twitch"]);
        }

        #[tokio::test]
        async fn keeps_only_id_keyed_voice_alias() {
            let fx = fixture().await;
            sqlx::query(
                "INSERT INTO voice_aliases (id, alias_key, engine_id, voice_id, unmapped_since)
                 VALUES ('kept', 'twitch:123', 'piper', 'voice', NULL),
                        ('gone', 'login', 'piper', 'voice', ?1)",
            )
            .bind(to_epoch_ms(cutoff() - Duration::days(1)))
            .execute(fx.pools.writer())
            .await
            .unwrap();

            fx.prune(PlatformStore::ProvisionalVoiceAliases).await;

            let aliases: Vec<String> = sqlx::query_scalar("SELECT alias_key FROM voice_aliases")
                .fetch_all(fx.pools.writer())
                .await
                .unwrap();
            assert_eq!(aliases, ["twitch:123"]);
        }

        #[tokio::test]
        async fn keeps_ban_reported_again_within_window() {
            let fx = fixture().await;
            let repo = SqliteBanLedgerRepo::new(fx.pools.clone());
            let first_report = cutoff() - Duration::days(10);
            let entry = BanLedgerEntry {
                key: BanLedgerKey {
                    platform: PlatformId::Kick,
                    channel_id: "channel".to_owned(),
                    viewer_id: "viewer".to_owned(),
                },
                viewer_name: "viewer".to_owned(),
                reason: None,
                moderator: None,
                banned_at: first_report,
                expires_at: None,
                platform_ban_id: None,
                origin: BanOrigin::Observed,
            };
            repo.upsert(&entry, first_report).await.unwrap();
            repo.upsert(&entry, now() - Duration::days(1))
                .await
                .unwrap();

            fx.prune(PlatformStore::BanLedger).await;

            assert_eq!(fx.count(PlatformStore::BanLedger).await, 1);
        }

        #[rstest]
        #[case::scheduled_runs_removed(PlatformStore::ScheduledRuns, cutoff() - ONE_MS, 1)]
        #[case::scheduled_runs_kept(PlatformStore::ScheduledRuns, now(), 0)]
        #[case::other_store_removed(PlatformStore::EventLog, cutoff() - ONE_MS, 0)]
        #[tokio::test]
        async fn advances_scheduled_run_revision_only_when_scheduled_runs_removed(
            #[case] store: PlatformStore,
            #[case] aged_at: OffsetDateTime,
            #[case] expected_revision: u64,
        ) {
            let fx = fixture().await;
            fx.insert(store, "run", Rows::aged_at(aged_at)).await;

            fx.prune(store).await;

            assert_eq!(fx.revision.current(), expected_revision);
        }
    }

    mod prune_everything_before {
        use super::*;

        #[tokio::test]
        async fn keeps_alias_keyed_by_platform_user_id() {
            let fx = fixture().await;
            let alias = forge_speech_types::VoiceAlias {
                id: forge_speech_types::AliasId::from_string("imported".to_owned()),
                alias_key: "twitch:42".to_owned(),
                viewer_name: String::new(),
                engine_id: forge_speech_types::EngineId("piper".to_owned()),
                voice_id: forge_speech_types::VoiceId("voice".to_owned()),
                pitch_semitones: None,
                rate_multiplier: None,
                state: forge_speech_types::AliasState::Active,
            };
            let mut conn = fx.pools.writer().acquire().await.unwrap();
            crate::repos::voice_alias::upsert_alias(
                &mut conn,
                &alias,
                crate::repos::voice_alias::AliasKeyOrigin::PlatformUserId,
            )
            .await
            .unwrap();
            drop(conn);

            fx.age_out
                .prune_everything_before(
                    OffsetDateTime::from_unix_timestamp(4_102_444_800).unwrap(),
                    CHUNK_ROWS,
                )
                .await
                .unwrap();

            assert_eq!(fx.count(PlatformStore::ProvisionalVoiceAliases).await, 1);
        }
    }
}
