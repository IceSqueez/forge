use async_trait::async_trait;
use forge_speech_types::{
    AliasId, AliasState, AssignmentStrategy, EngineId, IgnoreProfile, VoiceAlias, VoiceId,
};
use forge_storage::settings::core_settings;
use forge_storage::{StorageError, VoiceAliasRepo, write_setting};

use crate::codec::alias_key::{handle_of, platform_scoped};
use crate::codec::epoch::epoch_ms_now;
use crate::error::SqliteStorageError;
use crate::pool::SqlitePools;
use crate::repos::settings::SqliteSettingsRepo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AliasKeyOrigin {
    Unverified,
    PlatformUserId,
}

pub(crate) async fn upsert_alias(
    conn: &mut sqlx::SqliteConnection,
    alias: &VoiceAlias,
    origin: AliasKeyOrigin,
) -> Result<VoiceAlias, StorageError> {
    let state_str = match alias.state {
        AliasState::Active => "Active",
        AliasState::Blocked => "Blocked",
    };

    let viewer_holder: Option<(String,)> =
        sqlx::query_as("SELECT id FROM voice_aliases WHERE alias_key = ?")
            .bind(&alias.alias_key)
            .fetch_optional(&mut *conn)
            .await
            .map_err(SqliteStorageError::Sqlx)?;

    let stored_id = match viewer_holder {
        Some((holder_id,)) if holder_id != alias.id.as_str() => {
            let id_is_stored: Option<(i64,)> =
                sqlx::query_as("SELECT 1 FROM voice_aliases WHERE id = ?")
                    .bind(alias.id.as_str())
                    .fetch_optional(&mut *conn)
                    .await
                    .map_err(SqliteStorageError::Sqlx)?;
            if id_is_stored.is_some() {
                return Err(StorageError::AliasViewerTaken);
            }
            AliasId::from_string(holder_id)
        }
        _ => alias.id.clone(),
    };

    let keyed_by_platform_user_id =
        origin == AliasKeyOrigin::PlatformUserId && platform_scoped(&alias.alias_key).is_some();
    let unmapped_since =
        if keyed_by_platform_user_id || is_known_viewer_key(conn, &alias.alias_key).await? {
            None
        } else {
            Some(epoch_ms_now())
        };

    sqlx::query(
        "INSERT INTO voice_aliases
            (id, alias_key, engine_id, voice_id,
             pitch_semitones, rate_multiplier, state, unmapped_since)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
            alias_key       = excluded.alias_key,
            engine_id       = excluded.engine_id,
            voice_id        = excluded.voice_id,
            pitch_semitones = excluded.pitch_semitones,
            rate_multiplier = excluded.rate_multiplier,
            state           = excluded.state,
            unmapped_since  = CASE
                WHEN excluded.unmapped_since IS NULL THEN NULL
                WHEN voice_aliases.alias_key = excluded.alias_key
                    THEN voice_aliases.unmapped_since
                ELSE excluded.unmapped_since
            END",
    )
    .bind(stored_id.as_str())
    .bind(&alias.alias_key)
    .bind(&alias.engine_id.0)
    .bind(&alias.voice_id.0)
    .bind(alias.pitch_semitones.map(f64::from))
    .bind(alias.rate_multiplier.map(f64::from))
    .bind(state_str)
    .bind(unmapped_since)
    .execute(&mut *conn)
    .await
    .map_err(SqliteStorageError::Sqlx)?;

    Ok(VoiceAlias {
        id: stored_id,
        ..alias.clone()
    })
}

async fn is_known_viewer_key(
    conn: &mut sqlx::SqliteConnection,
    alias_key: &str,
) -> Result<bool, StorageError> {
    let Some((platform, viewer_id)) = platform_scoped(alias_key) else {
        return Ok(false);
    };
    let known: Option<(i64,)> =
        sqlx::query_as("SELECT 1 FROM viewers WHERE platform = ? AND viewer_id = ?")
            .bind(platform.as_str())
            .bind(viewer_id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(SqliteStorageError::Sqlx)?;
    Ok(known.is_some())
}

pub(crate) async fn store_ignore_profile<'e>(
    executor: impl sqlx::SqliteExecutor<'e>,
    profile: &IgnoreProfile,
) -> Result<(), StorageError> {
    let voice_ids_json =
        serde_json::to_string(&profile.excluded_voice_ids).map_err(StorageError::Serialization)?;
    let locales_json =
        serde_json::to_string(&profile.excluded_locales).map_err(StorageError::Serialization)?;
    sqlx::query(
        "INSERT INTO ignore_profile(id, excluded_voice_ids, excluded_locales)
         VALUES(1, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
            excluded_voice_ids = excluded.excluded_voice_ids,
            excluded_locales   = excluded.excluded_locales",
    )
    .bind(&voice_ids_json)
    .bind(&locales_json)
    .execute(executor)
    .await
    .map_err(SqliteStorageError::Sqlx)?;
    Ok(())
}

macro_rules! alias_select {
    () => {
        "SELECT a.id, a.alias_key, v.username AS viewer_name, a.engine_id, a.voice_id,
                a.pitch_semitones, a.rate_multiplier, a.state
         FROM voice_aliases a
         LEFT JOIN viewers v
           ON v.platform = substr(a.alias_key, 1, instr(a.alias_key, ':') - 1)
          AND v.viewer_id = substr(a.alias_key, instr(a.alias_key, ':') + 1)"
    };
}

pub struct SqliteVoiceAliasRepo {
    db: SqlitePools,
}

impl SqliteVoiceAliasRepo {
    pub fn new(db: SqlitePools) -> Self {
        Self { db }
    }
}

#[derive(sqlx::FromRow)]
struct AliasRow {
    id: String,
    alias_key: String,
    viewer_name: Option<String>,
    engine_id: String,
    voice_id: String,
    pitch_semitones: Option<f64>,
    rate_multiplier: Option<f64>,
    state: String,
}

fn decode_alias_row(row: AliasRow) -> Result<VoiceAlias, StorageError> {
    let state = match row.state.as_str() {
        "Active" => AliasState::Active,
        "Blocked" => AliasState::Blocked,
        other => {
            return Err(StorageError::Parse(format!(
                "unknown voice alias state '{other}'"
            )));
        }
    };
    let viewer_name = row
        .viewer_name
        .unwrap_or_else(|| handle_of(&row.alias_key).to_owned());
    Ok(VoiceAlias {
        id: AliasId::from_string(row.id),
        alias_key: row.alias_key,
        viewer_name,
        engine_id: EngineId(row.engine_id),
        voice_id: VoiceId(row.voice_id),
        pitch_semitones: row.pitch_semitones.map(|v| v as f32),
        rate_multiplier: row.rate_multiplier.map(|v| v as f32),
        state,
    })
}

#[async_trait]
impl VoiceAliasRepo for SqliteVoiceAliasRepo {
    async fn list(&self) -> Result<Vec<VoiceAlias>, StorageError> {
        let rows: Vec<AliasRow> = sqlx::query_as(concat!(
            alias_select!(),
            " ORDER BY COALESCE(v.username, a.alias_key) COLLATE NOCASE"
        ))
        .fetch_all(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        rows.into_iter().map(decode_alias_row).collect()
    }

    async fn list_portable(&self) -> Result<Vec<VoiceAlias>, StorageError> {
        let rows: Vec<AliasRow> = sqlx::query_as(
            "SELECT id, alias_key, '' AS viewer_name, engine_id, voice_id,
                    pitch_semitones, rate_multiplier, state
             FROM voice_aliases
             WHERE unmapped_since IS NULL
             ORDER BY alias_key",
        )
        .fetch_all(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        rows.into_iter().map(decode_alias_row).collect()
    }

    async fn upsert(&self, alias: &VoiceAlias) -> Result<VoiceAlias, StorageError> {
        let mut tx = self
            .db
            .writer()
            .begin()
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        let stored = upsert_alias(&mut tx, alias, AliasKeyOrigin::Unverified).await?;
        tx.commit().await.map_err(SqliteStorageError::Sqlx)?;
        Ok(stored)
    }

    async fn delete(&self, id: &AliasId) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM voice_aliases WHERE id = ?")
            .bind(id.as_str())
            .execute(self.db.writer())
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        Ok(())
    }

    async fn find_by_alias_key(&self, alias_key: &str) -> Result<Option<VoiceAlias>, StorageError> {
        let row: Option<AliasRow> =
            sqlx::query_as(concat!(alias_select!(), " WHERE a.alias_key = ? LIMIT 1"))
                .bind(alias_key)
                .fetch_optional(self.db.reader())
                .await
                .map_err(SqliteStorageError::Sqlx)?;

        row.map(decode_alias_row).transpose()
    }

    async fn get_strategy(&self) -> Result<AssignmentStrategy, StorageError> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT value FROM settings WHERE key = ?")
                .bind(core_settings::VOICE_ASSIGNMENT_STRATEGY.name())
                .fetch_optional(self.db.reader())
                .await
                .map_err(SqliteStorageError::Sqlx)?;

        match row.and_then(|(v,)| v) {
            None => Ok(AssignmentStrategy::default()),
            Some(json) => serde_json::from_str(&json).map_err(StorageError::Serialization),
        }
    }

    async fn set_strategy(&self, strategy: &AssignmentStrategy) -> Result<(), StorageError> {
        write_setting(
            &SqliteSettingsRepo::new(self.db.clone()),
            &core_settings::VOICE_ASSIGNMENT_STRATEGY,
            strategy,
        )
        .await
    }

    async fn get_ignore_profile(&self) -> Result<IgnoreProfile, StorageError> {
        #[derive(sqlx::FromRow)]
        struct IgnoreProfileRow {
            excluded_voice_ids: String,
            excluded_locales: String,
        }

        let row: Option<IgnoreProfileRow> = sqlx::query_as(
            "SELECT excluded_voice_ids, excluded_locales FROM ignore_profile WHERE id = 1",
        )
        .fetch_optional(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        match row {
            None => Ok(IgnoreProfile::default()),
            Some(row) => {
                let excluded_voice_ids: Vec<VoiceId> =
                    serde_json::from_str(&row.excluded_voice_ids)
                        .map_err(StorageError::Serialization)?;
                let excluded_locales: Vec<String> = serde_json::from_str(&row.excluded_locales)
                    .map_err(StorageError::Serialization)?;
                Ok(IgnoreProfile {
                    excluded_voice_ids,
                    excluded_locales,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqliteBackend;
    use crate::test_support::{Sandboxed, sandboxed_file_backend};
    use forge_speech_types::AliasState;
    use forge_storage::DataProvider;

    async fn open() -> Sandboxed<SqliteBackend> {
        sandboxed_file_backend([0xab; 32]).await
    }

    fn sample_alias() -> VoiceAlias {
        VoiceAlias {
            id: AliasId::generate(),
            alias_key: "123456".into(),
            viewer_name: "testviewer".into(),
            engine_id: EngineId("piper".into()),
            voice_id: VoiceId("uk_UA-ukrainian-medium".into()),
            pitch_semitones: None,
            rate_multiplier: None,
            state: AliasState::Active,
        }
    }

    fn alias(id: &str, alias_key: &str, voice: &str) -> VoiceAlias {
        VoiceAlias {
            id: AliasId::from_string(id.into()),
            alias_key: alias_key.into(),
            voice_id: VoiceId(voice.into()),
            ..sample_alias()
        }
    }

    async fn rows(repo: &dyn VoiceAliasRepo) -> Vec<(String, String, String)> {
        let mut rows: Vec<(String, String, String)> = repo
            .list()
            .await
            .expect("list")
            .into_iter()
            .map(|a| (a.id.as_str().to_owned(), a.alias_key, a.voice_id.0))
            .collect();
        rows.sort();
        rows
    }

    fn row(id: &str, alias_key: &str, voice: &str) -> (String, String, String) {
        (id.into(), alias_key.into(), voice.into())
    }

    mod get_strategy {
        use super::*;

        #[tokio::test]
        async fn defaults_to_deterministic_by_name() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();

            let strategy = repo.get_strategy().await.unwrap();

            assert_eq!(strategy, AssignmentStrategy::DeterministicByName);
        }
    }

    mod set_strategy {
        use super::*;

        #[tokio::test]
        async fn round_trips_strategy() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            let strategy = AssignmentStrategy::Single {
                voice_id: VoiceId("uk_UA-ukrainian-medium".into()),
                engine_id: EngineId("piper".into()),
            };

            repo.set_strategy(&strategy).await.unwrap();

            assert_eq!(repo.get_strategy().await.unwrap(), strategy);
        }
    }

    mod get_ignore_profile {
        use super::*;

        #[tokio::test]
        async fn defaults_to_empty() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();

            let profile = repo.get_ignore_profile().await.unwrap();

            assert!(profile.excluded_voice_ids.is_empty());
            assert!(profile.excluded_locales.is_empty());
        }
    }

    mod set_ignore_profile {
        use super::*;

        #[tokio::test]
        async fn round_trips_profile() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            let profile = IgnoreProfile {
                excluded_voice_ids: vec![VoiceId("boring".into())],
                excluded_locales: vec!["de-DE".into()],
            };

            backend
                .commit_changes(&[forge_storage::StoreChange::SetIgnoreProfile(Box::new(
                    profile.clone(),
                ))])
                .await
                .unwrap();

            let back = repo.get_ignore_profile().await.unwrap();
            assert_eq!(
                (back.excluded_voice_ids, back.excluded_locales),
                (profile.excluded_voice_ids, profile.excluded_locales)
            );
        }
    }

    mod find_by_alias_key {
        use super::*;

        #[tokio::test]
        async fn returns_none_when_key_is_unknown() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();

            let result = repo.find_by_alias_key("nobody").await.unwrap();

            assert!(result.is_none());
        }
    }

    mod delete {
        use super::*;

        #[tokio::test]
        async fn removes_alias() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            let alias = sample_alias();
            repo.upsert(&alias).await.unwrap();

            repo.delete(&alias.id).await.unwrap();

            assert!(
                repo.find_by_alias_key(&alias.alias_key)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }

    mod upsert {
        use super::*;

        #[tokio::test]
        async fn stores_alias_findable_by_key() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            let alias = sample_alias();

            repo.upsert(&alias).await.unwrap();

            let found = repo
                .find_by_alias_key(&alias.alias_key)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                (found.id, found.engine_id, found.voice_id),
                (alias.id, alias.engine_id, alias.voice_id)
            );
        }

        #[tokio::test]
        async fn updates_in_place_when_viewer_known_under_new_id() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            repo.upsert(&alias("stored", "v1", "old-voice"))
                .await
                .unwrap();

            repo.upsert(&alias("fresh", "v1", "new-voice"))
                .await
                .unwrap();

            assert_eq!(
                rows(repo.as_ref()).await,
                [row("stored", "v1", "new-voice")]
            );
        }

        #[tokio::test]
        async fn moves_alias_when_id_known_under_new_key() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            repo.upsert(&alias("a", "v1", "voice")).await.unwrap();

            repo.upsert(&alias("a", "v2", "voice")).await.unwrap();

            assert_eq!(rows(repo.as_ref()).await, [row("a", "v2", "voice")]);
        }

        #[tokio::test]
        async fn refuses_move_onto_viewer_held_by_other_alias() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            repo.upsert(&alias("a", "v1", "voice-a")).await.unwrap();
            repo.upsert(&alias("b", "v2", "voice-b")).await.unwrap();

            let result = repo.upsert(&alias("a", "v2", "voice-edited")).await;

            assert!(matches!(result, Err(StorageError::AliasViewerTaken)));
        }

        #[tokio::test]
        async fn keeps_rows_unchanged_when_move_is_refused() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            repo.upsert(&alias("a", "v1", "voice-a")).await.unwrap();
            repo.upsert(&alias("b", "v2", "voice-b")).await.unwrap();

            repo.upsert(&alias("a", "v2", "voice-edited"))
                .await
                .unwrap_err();

            assert_eq!(
                rows(repo.as_ref()).await,
                [row("a", "v1", "voice-a"), row("b", "v2", "voice-b")]
            );
        }

        #[tokio::test]
        async fn returns_stored_id_with_caller_fields_when_viewer_known() {
            let backend = open().await;
            let repo = backend.voice_alias_repo();
            repo.upsert(&alias("stored", "v1", "old-voice"))
                .await
                .unwrap();
            let edit = VoiceAlias {
                viewer_name: "renamed".into(),
                engine_id: EngineId("espeak".into()),
                pitch_semitones: Some(-3.0),
                rate_multiplier: Some(1.5),
                state: AliasState::Blocked,
                ..alias("fresh", "v1", "new-voice")
            };

            let returned = repo.upsert(&edit).await.unwrap();

            assert_eq!(
                (
                    returned.id.as_str(),
                    returned.alias_key.as_str(),
                    returned.viewer_name.as_str(),
                    returned.engine_id.0.as_str(),
                    returned.voice_id.0.as_str(),
                    returned.pitch_semitones,
                    returned.rate_multiplier,
                    returned.state,
                ),
                (
                    "stored",
                    "v1",
                    "renamed",
                    "espeak",
                    "new-voice",
                    Some(-3.0),
                    Some(1.5),
                    AliasState::Blocked,
                )
            );
        }
    }
}
