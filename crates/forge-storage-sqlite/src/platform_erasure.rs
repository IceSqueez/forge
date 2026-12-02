use forge_storage::PlatformDataErasure;
use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::codec::epoch::to_epoch_ms;
use crate::error::SqliteStorageError;
use crate::pool::SqlitePools;

const ERASE_CHUNK_ROWS: i64 = 1_000;

const ADOPT_CHAT_EVENTS: &str = "UPDATE event_log SET data_origin = ?1
     WHERE rowid IN (
         SELECT e.rowid FROM chat_history c JOIN event_log e ON e.id = c.event_id
         WHERE c.source = ?1 AND e.data_origin NOT IN (?1, 'unattributed')
           AND c.received_at < ?3 AND e.timestamp < ?3
         LIMIT ?2
     )";

const ADOPT_CAUSED_EVENTS: &str = "UPDATE event_log SET data_origin = ?1
     WHERE rowid IN (
         SELECT child.rowid FROM event_log parent
         JOIN event_log child ON child.caused_by = parent.id
         WHERE parent.data_origin IN (?1, 'unattributed')
           AND child.data_origin NOT IN (?1, 'unattributed')
           AND parent.timestamp < ?3 AND child.timestamp < ?3
         LIMIT ?2
     )";

const ADOPT_TRIGGERED_RUNS: &str = "UPDATE action_history SET data_origin = ?1
     WHERE id IN (
         SELECT h.id FROM event_log e
         JOIN action_history h ON h.triggering_event_id = e.id
         WHERE e.data_origin IN (?1, 'unattributed')
           AND h.data_origin NOT IN (?1, 'unattributed')
           AND e.timestamp < ?3 AND h.started_at < ?3
         LIMIT ?2
     )";

const ADOPT_TRIGGERED_SCHEDULED_RUNS: &str = "UPDATE scheduled_runs SET data_origin = ?1
     WHERE id IN (
         SELECT s.id FROM event_log e
         JOIN scheduled_runs s ON s.trigger_event_id = e.id
         WHERE e.data_origin IN (?1, 'unattributed')
           AND s.data_origin NOT IN (?1, 'unattributed')
           AND e.timestamp < ?3 AND s.scheduled_at < ?3
         LIMIT ?2
     )";

const DELETE_ACTION_RUNS: &str = "DELETE FROM action_history WHERE id IN (
     SELECT id FROM action_history
     WHERE data_origin IN (?1, 'unattributed') AND started_at < ?3 LIMIT ?2
 )";

const DELETE_SCHEDULED_RUNS: &str = "DELETE FROM scheduled_runs WHERE id IN (
     SELECT id FROM scheduled_runs
     WHERE data_origin IN (?1, 'unattributed') AND scheduled_at < ?3 LIMIT ?2
 )";

const DELETE_CHAT_MESSAGES: &str = "DELETE FROM chat_history WHERE seq IN (
     SELECT seq FROM chat_history WHERE source = ?1 AND received_at < ?3 LIMIT ?2
 )";

const DELETE_EVENTS: &str = "DELETE FROM event_log WHERE rowid IN (
     SELECT rowid FROM event_log
     WHERE data_origin IN (?1, 'unattributed') AND timestamp < ?3 LIMIT ?2
 )";

const DELETE_VIEWERS: &str = "DELETE FROM viewers WHERE rowid IN (
     SELECT rowid FROM viewers
     WHERE platform = ?1 AND last_seen_at < ?3 LIMIT ?2
 )";

const DELETE_BANS: &str = "DELETE FROM ban_ledger WHERE (platform, channel_id, viewer_id) IN (
     SELECT platform, channel_id, viewer_id FROM ban_ledger
     WHERE platform = ?1 AND last_reported_at < ?3 LIMIT ?2
 )";

const DELETE_LATEST_VALUES: &str = "DELETE FROM latest_values WHERE (slot, platform) IN (
     SELECT slot, platform FROM latest_values
     WHERE platform = ?1 AND occurred_at < ?3 AND updated_at < ?3 LIMIT ?2
 )";

const DELETE_FOLLOWS: &str = "DELETE FROM follow_knowledge WHERE rowid IN (
     SELECT rowid FROM follow_knowledge WHERE platform = ?1 AND observed_at < ?3 LIMIT ?2
 )";

const DELETE_PROVISIONAL_USER_GLOBALS: &str = "DELETE FROM user_globals WHERE rowid IN (
     SELECT rowid FROM user_globals
     WHERE unmapped_since < ?3 AND last_modified < ?3 LIMIT ?2
 )";

const DELETE_PROVISIONAL_VOICE_ALIASES: &str = "DELETE FROM voice_aliases WHERE id IN (
     SELECT id FROM voice_aliases
     WHERE unmapped_since < ?3
       AND (
           substr(alias_key, 1, instr(alias_key, ':') - 1) = ?1
           OR substr(alias_key, 1, instr(alias_key, ':') - 1)
               NOT IN (SELECT value FROM json_each(?4))
       )
     LIMIT ?2
 )";

#[derive(Clone, Copy)]
struct ErasureScope {
    platform: &'static str,
    recorded_before: i64,
}

pub(crate) async fn erase_platform_data(
    db: &SqlitePools,
    platform: PlatformId,
    recorded_before: OffsetDateTime,
) -> Result<PlatformDataErasure, SqliteStorageError> {
    let scope = ErasureScope {
        platform: platform.as_str(),
        recorded_before: to_epoch_ms(recorded_before),
    };
    repeat_until_short(db, ADOPT_CHAT_EVENTS, scope).await?;
    while run_chunk(db, ADOPT_CAUSED_EVENTS, scope).await? > 0 {}
    repeat_until_short(db, ADOPT_TRIGGERED_RUNS, scope).await?;
    repeat_until_short(db, ADOPT_TRIGGERED_SCHEDULED_RUNS, scope).await?;

    Ok(PlatformDataErasure {
        action_runs: repeat_until_short(db, DELETE_ACTION_RUNS, scope).await?,
        scheduled_runs: repeat_until_short(db, DELETE_SCHEDULED_RUNS, scope).await?,
        chat_messages: repeat_until_short(db, DELETE_CHAT_MESSAGES, scope).await?,
        events: repeat_until_short(db, DELETE_EVENTS, scope).await?,
        viewers: repeat_until_short(db, DELETE_VIEWERS, scope).await?,
        bans: repeat_until_short(db, DELETE_BANS, scope).await?,
        latest_values: repeat_until_short(db, DELETE_LATEST_VALUES, scope).await?,
        follows: repeat_until_short(db, DELETE_FOLLOWS, scope).await?,
        provisional_user_globals: repeat_until_short(db, DELETE_PROVISIONAL_USER_GLOBALS, scope)
            .await?,
        provisional_voice_aliases: erase_provisional_voice_aliases(db, scope).await?,
    })
}

fn known_platform_labels() -> String {
    serde_json::Value::from(
        PlatformId::ALL
            .iter()
            .map(|platform| platform.as_str())
            .collect::<Vec<_>>(),
    )
    .to_string()
}

async fn erase_provisional_voice_aliases(
    db: &SqlitePools,
    scope: ErasureScope,
) -> Result<u64, SqliteStorageError> {
    let known_platforms = known_platform_labels();
    let mut affected = 0;
    loop {
        let chunk = sqlx::query(DELETE_PROVISIONAL_VOICE_ALIASES)
            .bind(scope.platform)
            .bind(ERASE_CHUNK_ROWS)
            .bind(scope.recorded_before)
            .bind(&known_platforms)
            .execute(db.writer())
            .await?
            .rows_affected();
        affected += chunk;
        if chunk < ERASE_CHUNK_ROWS.unsigned_abs() {
            return Ok(affected);
        }
    }
}

async fn repeat_until_short(
    db: &SqlitePools,
    statement: &'static str,
    scope: ErasureScope,
) -> Result<u64, SqliteStorageError> {
    let mut affected = 0;
    loop {
        let chunk = run_chunk(db, statement, scope).await?;
        affected += chunk;
        if chunk < ERASE_CHUNK_ROWS.unsigned_abs() {
            return Ok(affected);
        }
    }
}

async fn run_chunk(
    db: &SqlitePools,
    statement: &'static str,
    scope: ErasureScope,
) -> Result<u64, SqliteStorageError> {
    Ok(sqlx::query(statement)
        .bind(scope.platform)
        .bind(ERASE_CHUNK_ROWS)
        .bind(scope.recorded_before)
        .execute(db.writer())
        .await?
        .rows_affected())
}
