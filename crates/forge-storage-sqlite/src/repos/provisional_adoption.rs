use forge_storage::StorageError;
use forge_types::PlatformId;
use sqlx::SqliteConnection;

use crate::codec::alias_key::scoped_key;
use crate::error::SqliteStorageError;

macro_rules! provisional_login_match {
    ($table:literal, $lowered:literal, $raw:literal) => {
        concat!(
            $table,
            ".platform = '' AND (",
            $table,
            ".user_id = ",
            $lowered,
            " OR lower(",
            $table,
            ".user_id) = lower(",
            $raw,
            "))"
        )
    };
}

const ANY_PROVISIONAL: &str = "SELECT EXISTS(SELECT 1 FROM user_globals WHERE unmapped_since IS NOT NULL) \
     OR EXISTS(SELECT 1 FROM voice_aliases WHERE unmapped_since IS NOT NULL)";

const LOGIN_HAS_PROVISIONAL: &str = concat!(
    "SELECT EXISTS(SELECT 1 FROM user_globals WHERE unmapped_since IS NOT NULL AND ",
    provisional_login_match!("user_globals", "?1", "?2"),
    ")"
);

const COPY_NEWEST_ONTO_VIEWER: &str = concat!(
    "INSERT INTO user_globals \
         (broadcaster_id, platform, user_id, name, value, type_tag, last_modified, unmapped_since) \
     SELECT g.broadcaster_id, ?1, ?2, g.name, g.value, g.type_tag, g.last_modified, NULL \
     FROM user_globals g \
     WHERE ",
    provisional_login_match!("g", "?3", "?4"),
    " AND NOT EXISTS (SELECT 1 FROM user_globals newer WHERE ",
    provisional_login_match!("newer", "?3", "?4"),
    " AND newer.broadcaster_id = g.broadcaster_id AND newer.name = g.name \
       AND (newer.last_modified > g.last_modified \
            OR (newer.last_modified = g.last_modified AND newer.rowid > g.rowid))) \
     ON CONFLICT(broadcaster_id, platform, user_id, name) DO UPDATE SET \
         value         = excluded.value, \
         type_tag      = excluded.type_tag, \
         last_modified = excluded.last_modified \
     WHERE excluded.last_modified > user_globals.last_modified"
);

const DELETE_PROVISIONAL: &str = concat!(
    "DELETE FROM user_globals WHERE ",
    provisional_login_match!("user_globals", "?1", "?2")
);

const LOGIN_HOLDERS: &str = "SELECT platform, viewer_id FROM viewers \
     WHERE lower(username) = lower(?1) OR username = ?1 \
     ORDER BY last_seen_at DESC";

const UNSCOPED_ALIAS_PENDING: &str = "SELECT EXISTS(SELECT 1 FROM voice_aliases \
     WHERE unmapped_since IS NOT NULL AND lower(alias_key) = lower(?1))";

const MAP_ID_KEYED_ALIAS: &str = "UPDATE voice_aliases SET unmapped_since = NULL WHERE alias_key = ? AND unmapped_since IS NOT NULL";

const REKEY_HANDLE_ALIAS: &str = "UPDATE voice_aliases SET alias_key = ?1, unmapped_since = NULL \
     WHERE id = ( \
         SELECT candidate.id FROM voice_aliases candidate \
         WHERE candidate.unmapped_since IS NOT NULL \
           AND (lower(candidate.alias_key) = lower(?2) OR lower(candidate.alias_key) = lower(?3)) \
         ORDER BY (lower(candidate.alias_key) = lower(?2)) DESC, candidate.unmapped_since DESC \
         LIMIT 1) \
       AND NOT EXISTS (SELECT 1 FROM voice_aliases taken WHERE taken.alias_key = ?1)";

pub(crate) async fn any_provisional(conn: &mut SqliteConnection) -> Result<bool, StorageError> {
    let (pending,): (bool,) = sqlx::query_as(ANY_PROVISIONAL)
        .fetch_one(conn)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    Ok(pending)
}

pub(crate) async fn login_has_provisional<'e, E>(
    executor: E,
    login: &str,
) -> Result<bool, StorageError>
where
    E: sqlx::SqliteExecutor<'e>,
{
    let (pending,): (bool,) = sqlx::query_as(LOGIN_HAS_PROVISIONAL)
        .bind(login.to_lowercase())
        .bind(login)
        .fetch_one(executor)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    Ok(pending)
}

pub(crate) async fn adopt_user_globals(
    conn: &mut SqliteConnection,
    platform: PlatformId,
    viewer_id: &str,
    login: &str,
) -> Result<u64, StorageError> {
    let lowered = login.to_lowercase();
    sqlx::query(COPY_NEWEST_ONTO_VIEWER)
        .bind(platform.as_str())
        .bind(viewer_id)
        .bind(&lowered)
        .bind(login)
        .execute(&mut *conn)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    let adopted = sqlx::query(DELETE_PROVISIONAL)
        .bind(&lowered)
        .bind(login)
        .execute(&mut *conn)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    Ok(adopted.rows_affected())
}

pub(crate) async fn login_holders<'e, E>(
    executor: E,
    login: &str,
) -> Result<Vec<(PlatformId, String)>, StorageError>
where
    E: sqlx::SqliteExecutor<'e>,
{
    let rows: Vec<(String, String)> = sqlx::query_as(LOGIN_HOLDERS)
        .bind(login)
        .fetch_all(executor)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    Ok(rows
        .into_iter()
        .filter_map(|(label, viewer_id)| {
            PlatformId::from_canonical(&label)
                .filter(|platform| platform.issues_unique_logins())
                .map(|platform| (platform, viewer_id))
        })
        .collect())
}

pub(crate) async fn login_held_only_by(
    conn: &mut SqliteConnection,
    login: &str,
    platform: PlatformId,
    viewer_id: &str,
) -> Result<bool, StorageError> {
    if !platform.issues_unique_logins() {
        return Ok(false);
    }
    let holders = login_holders(conn, login).await?;
    Ok(holders
        .iter()
        .all(|(holder, holder_id)| *holder == platform && holder_id == viewer_id))
}

async fn unscoped_alias_pending(
    conn: &mut SqliteConnection,
    username: &str,
) -> Result<bool, StorageError> {
    let (pending,): (bool,) = sqlx::query_as(UNSCOPED_ALIAS_PENDING)
        .bind(username)
        .fetch_one(conn)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    Ok(pending)
}

async fn adopt_voice_aliases(
    conn: &mut SqliteConnection,
    platform: PlatformId,
    viewer_id: &str,
    username: &str,
    unscoped_adoptable: bool,
) -> Result<(), StorageError> {
    let viewer_key = scoped_key(platform, viewer_id);
    sqlx::query(MAP_ID_KEYED_ALIAS)
        .bind(&viewer_key)
        .execute(&mut *conn)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    if !platform.issues_unique_logins() {
        return Ok(());
    }
    sqlx::query(REKEY_HANDLE_ALIAS)
        .bind(&viewer_key)
        .bind(scoped_key(platform, username))
        .bind(unscoped_adoptable.then_some(username))
        .execute(&mut *conn)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
    Ok(())
}

pub(crate) async fn adopt_sighting(
    conn: &mut SqliteConnection,
    platform: PlatformId,
    viewer_id: &str,
    username: &str,
) -> Result<(), StorageError> {
    let login_pending = platform.issues_unique_logins()
        && (login_has_provisional(&mut *conn, username).await?
            || unscoped_alias_pending(conn, username).await?);
    let unambiguous =
        login_pending && login_held_only_by(conn, username, platform, viewer_id).await?;
    if unambiguous {
        adopt_user_globals(conn, platform, viewer_id, username).await?;
    }
    adopt_voice_aliases(conn, platform, viewer_id, username, unambiguous).await
}
