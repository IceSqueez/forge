use std::sync::Arc;

use async_trait::async_trait;
use forge_speak_queue::{SpeakCommand, SpeakQueueHandle};
use forge_storage::VoiceAliasRepo;
use forge_types::PlatformId;

use crate::integration_sign_out::PlatformDataErasure;

pub(crate) struct SpeakAliasReload {
    repo: Arc<dyn VoiceAliasRepo>,
    speak: SpeakQueueHandle,
}

impl SpeakAliasReload {
    pub(crate) fn new(repo: Arc<dyn VoiceAliasRepo>, speak: SpeakQueueHandle) -> Self {
        Self { repo, speak }
    }
}

#[async_trait]
impl PlatformDataErasure for SpeakAliasReload {
    async fn erase(&self, platform: PlatformId) {
        let aliases = match self.repo.list().await {
            Ok(aliases) => aliases,
            Err(error) => {
                tracing::warn!(%error, platform = platform.as_str(), "voice aliases could not be reloaded after erasure");
                return;
            }
        };
        if let Err(error) = self.speak.send(SpeakCommand::ReplaceAliases(aliases)).await {
            tracing::warn!(%error, platform = platform.as_str(), "speak queue missed the voice alias reload after erasure");
        }
    }
}
