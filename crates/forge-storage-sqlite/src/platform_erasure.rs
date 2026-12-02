use forge_storage::PlatformDataErasure;
use forge_types::PlatformId;

use crate::error::SqliteStorageError;
use crate::pool::SqlitePools;

const ERASE_CHUNK_ROWS: i64 = 1_000;

const ADOPT_CHAT_EVENTS: &str = "UPDATE event_log SET data_origin = ?1
     WHERE rowid IN (
         SELECT e.rowid FROM chat_history c JOIN event_log e ON e.id = c.event_id
         WHERE c.source = ?1 AND e.data_origin NOT IN (?1, 'unattributed')
         LIMIT ?2
     )";

const ADOPT_CAUSED_EVENTS: &str = "UPDATE event_log SET data_origin = ?1
     WHERE rowid IN (
         SELECT child.rowid FROM event_log parent
         JOIN event_log child ON child.caused_by = parent.id
         WHERE parent.data_origin IN (?1, 'unattributed')
           AND child.data_origin NOT IN (?1, 'unattributed')
         LIMIT ?2
     )";

const ADOPT_TRIGGERED_RUNS: &str = "UPDATE action_history SET data_origin = ?1
     WHERE id IN (
         SELECT h.id FROM event_log e
         JOIN action_history h ON h.triggering_event_id = e.id
         WHERE e.data_origin IN (?1, 'unattributed')
           AND h.data_origin NOT IN (?1, 'unattributed')
         LIMIT ?2
     )";

const ADOPT_TRIGGERED_SCHEDULED_RUNS: &str = "UPDATE scheduled_runs SET data_origin = ?1
     WHERE id IN (
         SELECT s.id FROM event_log e
         JOIN scheduled_runs s ON s.trigger_event_id = e.id
         WHERE e.data_origin IN (?1, 'unattributed')
           AND s.data_origin NOT IN (?1, 'unattributed')
         LIMIT ?2
     )";

const DELETE_ACTION_RUNS: &str = "DELETE FROM action_history WHERE id IN (
     SELECT id FROM action_history WHERE data_origin IN (?1, 'unattributed') LIMIT ?2
 )";

const DELETE_SCHEDULED_RUNS: &str = "DELETE FROM scheduled_runs WHERE id IN (
     SELECT id FROM scheduled_runs WHERE data_origin IN (?1, 'unattributed') LIMIT ?2
 )";

const DELETE_CHAT_MESSAGES: &str = "DELETE FROM chat_history WHERE seq IN (
     SELECT seq FROM chat_history WHERE source = ?1 LIMIT ?2
 )";

const DELETE_EVENTS: &str = "DELETE FROM event_log WHERE rowid IN (
     SELECT rowid FROM event_log WHERE data_origin IN (?1, 'unattributed') LIMIT ?2
 )";

const DELETE_VIEWERS: &str = "DELETE FROM viewers WHERE rowid IN (
     SELECT rowid FROM viewers WHERE platform = ?1 LIMIT ?2
 )";

const DELETE_BANS: &str = "DELETE FROM ban_ledger WHERE (platform, channel_id, viewer_id) IN (
     SELECT platform, channel_id, viewer_id FROM ban_ledger WHERE platform = ?1 LIMIT ?2
 )";

const DELETE_LATEST_VALUES: &str = "DELETE FROM latest_values WHERE (slot, platform) IN (
     SELECT slot, platform FROM latest_values WHERE platform = ?1 LIMIT ?2
 )";

const DELETE_FOLLOWS: &str = "DELETE FROM follow_knowledge WHERE rowid IN (
     SELECT rowid FROM follow_knowledge WHERE platform = ?1 LIMIT ?2
 )";

const DELETE_PROVISIONAL_USER_GLOBALS: &str = "DELETE FROM user_globals WHERE rowid IN (
     SELECT rowid FROM user_globals WHERE unmapped_since IS NOT NULL LIMIT ?2
 )";

const DELETE_PROVISIONAL_VOICE_ALIASES: &str = "DELETE FROM voice_aliases WHERE id IN (
     SELECT id FROM voice_aliases
     WHERE unmapped_since IS NOT NULL
       AND (
           substr(alias_key, 1, instr(alias_key, ':') - 1) = ?1
           OR substr(alias_key, 1, instr(alias_key, ':') - 1)
               NOT IN (SELECT value FROM json_each(?3))
       )
     LIMIT ?2
 )";

pub(crate) async fn erase_platform_data(
    db: &SqlitePools,
    platform: PlatformId,
) -> Result<PlatformDataErasure, SqliteStorageError> {
    let label = platform.as_str();
    repeat_until_short(db, ADOPT_CHAT_EVENTS, label).await?;
    while run_chunk(db, ADOPT_CAUSED_EVENTS, label).await? > 0 {}
    repeat_until_short(db, ADOPT_TRIGGERED_RUNS, label).await?;
    repeat_until_short(db, ADOPT_TRIGGERED_SCHEDULED_RUNS, label).await?;

    Ok(PlatformDataErasure {
        action_runs: repeat_until_short(db, DELETE_ACTION_RUNS, label).await?,
        scheduled_runs: repeat_until_short(db, DELETE_SCHEDULED_RUNS, label).await?,
        chat_messages: repeat_until_short(db, DELETE_CHAT_MESSAGES, label).await?,
        events: repeat_until_short(db, DELETE_EVENTS, label).await?,
        viewers: repeat_until_short(db, DELETE_VIEWERS, label).await?,
        bans: repeat_until_short(db, DELETE_BANS, label).await?,
        latest_values: repeat_until_short(db, DELETE_LATEST_VALUES, label).await?,
        follows: repeat_until_short(db, DELETE_FOLLOWS, label).await?,
        provisional_user_globals: repeat_until_short(db, DELETE_PROVISIONAL_USER_GLOBALS, label)
            .await?,
        provisional_voice_aliases: erase_provisional_voice_aliases(db, label).await?,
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
    platform: &'static str,
) -> Result<u64, SqliteStorageError> {
    let known_platforms = known_platform_labels();
    let mut affected = 0;
    loop {
        let chunk = sqlx::query(DELETE_PROVISIONAL_VOICE_ALIASES)
            .bind(platform)
            .bind(ERASE_CHUNK_ROWS)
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
    platform: &'static str,
) -> Result<u64, SqliteStorageError> {
    let mut affected = 0;
    loop {
        let chunk = run_chunk(db, statement, platform).await?;
        affected += chunk;
        if chunk < ERASE_CHUNK_ROWS.unsigned_abs() {
            return Ok(affected);
        }
    }
}

async fn run_chunk(
    db: &SqlitePools,
    statement: &'static str,
    platform: &'static str,
) -> Result<u64, SqliteStorageError> {
    Ok(sqlx::query(statement)
        .bind(platform)
        .bind(ERASE_CHUNK_ROWS)
        .execute(db.writer())
        .await?
        .rows_affected())
}
