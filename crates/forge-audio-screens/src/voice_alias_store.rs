use forge_speak_queue::{AliasKey, SpeakCommand, SpeakQueueHandle};
use forge_speech_types::{AliasId, VoiceAlias};
use forge_speech_types::{AliasState, EngineId, VoiceId};
use forge_storage::{StorageError, ViewerRepo, VoiceAliasRepo};
use forge_types::PlatformId;

pub(crate) struct ListedAlias {
    pub(crate) alias: VoiceAlias,
    pub(crate) known_viewer: bool,
}

pub(crate) async fn list_aliases(
    repo: &dyn VoiceAliasRepo,
    viewers: &dyn ViewerRepo,
) -> Result<Vec<ListedAlias>, StorageError> {
    let aliases = repo.list().await?;
    let mut listed = Vec::with_capacity(aliases.len());
    for alias in aliases {
        let key = AliasKey::parse(&alias.alias_key);
        let known_viewer = match key.platform {
            Some(platform) => viewers.get(platform, &key.handle).await?.is_some(),
            None => false,
        };
        listed.push(ListedAlias {
            alias,
            known_viewer,
        });
    }
    Ok(listed)
}

pub(crate) async fn viewer_id_key(
    viewers: &dyn ViewerRepo,
    typed_key: String,
) -> Result<String, StorageError> {
    let typed = AliasKey::parse(&typed_key);
    let wanted = typed.handle.to_lowercase();
    let known = viewers.list().await?;
    let mut named = known.into_iter().filter(|viewer| {
        typed
            .platform
            .is_none_or(|platform| platform == viewer.platform)
            && viewer.username.to_lowercase() == wanted
    });
    Ok(match (named.next(), named.next()) {
        (Some(viewer), None) => AliasKey::new(Some(viewer.platform), &viewer.viewer_id).to_stored(),
        _ => typed_key,
    })
}

pub(crate) async fn names_unknown_youtube_viewer(
    viewers: &dyn ViewerRepo,
    key: &str,
) -> Result<bool, StorageError> {
    let parsed = AliasKey::parse(key);
    match parsed.platform {
        Some(PlatformId::YouTube) => Ok(viewers
            .get(PlatformId::YouTube, &parsed.handle)
            .await?
            .is_none()),
        _ => Ok(false),
    }
}

pub async fn save_alias(
    repo: &dyn VoiceAliasRepo,
    speak: Option<&SpeakQueueHandle>,
    alias: &VoiceAlias,
    replaces_existing: bool,
) -> Result<VoiceAlias, StorageError> {
    let upserted = repo.upsert(alias).await?;
    let stored = match repo.find_by_alias_key(&upserted.alias_key).await {
        Ok(Some(stored)) => stored,
        Ok(None) => upserted,
        Err(error) => {
            tracing::warn!(%error, "saved voice alias could not be read back for its viewer name");
            upserted
        }
    };
    if let Some(handle) = speak {
        if replaces_existing
            && let Err(e) = handle
                .send(SpeakCommand::RemoveAlias(stored.id.clone()))
                .await
        {
            tracing::warn!(error = %e, "voice alias hot-reload (replace) failed");
        }
        if let Err(e) = handle.send(SpeakCommand::SetAlias(stored.clone())).await {
            tracing::warn!(error = %e, "voice alias hot-reload failed");
        }
    }
    Ok(stored)
}

pub async fn block_viewer(
    repo: &dyn VoiceAliasRepo,
    speak: Option<&SpeakQueueHandle>,
    key: String,
    viewer_name: String,
) -> Result<VoiceAlias, StorageError> {
    let alias = match repo.find_by_alias_key(&key).await? {
        Some(existing) => VoiceAlias {
            viewer_name,
            state: AliasState::Blocked,
            ..existing
        },
        None => VoiceAlias {
            id: AliasId::generate(),
            alias_key: key,
            viewer_name,
            engine_id: EngineId(String::new()),
            voice_id: VoiceId(String::new()),
            pitch_semitones: None,
            rate_multiplier: None,
            state: AliasState::Blocked,
        },
    };
    save_alias(repo, speak, &alias, false).await
}
