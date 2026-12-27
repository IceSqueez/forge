use std::sync::Arc;

use async_trait::async_trait;
use forge_speak_queue::{SpeakCommand, SpeakQueueHandle};
use forge_storage::VoiceAliasRepo;
use forge_types::PlatformId;
use time::OffsetDateTime;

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
    async fn erase(&self, platform: PlatformId, _: OffsetDateTime) {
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_speak_queue::{SpeakEventStream, VoiceAliasResolver};
    use forge_speech_types::{AliasId, AliasState, EngineId, VoiceAlias, VoiceId};
    use forge_storage::{MockVoiceAliasRepo, StorageError};

    use super::*;

    const HANG_GUARD: Duration = Duration::from_secs(10);

    fn alias(key: &str) -> VoiceAlias {
        VoiceAlias {
            id: AliasId::generate(),
            alias_key: key.to_owned(),
            viewer_name: String::new(),
            engine_id: EngineId("piper".to_owned()),
            voice_id: VoiceId("amy".to_owned()),
            pitch_semitones: None,
            rate_multiplier: None,
            state: AliasState::Active,
        }
    }

    fn speak_queue(aliases: Vec<VoiceAlias>) -> (SpeakQueueHandle, SpeakEventStream) {
        let resolver = VoiceAliasResolver::new(
            aliases,
            forge_speech_types::AssignmentStrategy::DeterministicByName,
            forge_speech_types::IgnoreProfile::default(),
            forge_speech_types::SynthesisDefaults::default(),
        );
        let deps = forge_speak_queue::QueueDeps {
            registry: forge_tts_core::TtsRegistry::new(),
            resolver,
            pipeline: forge_speak_queue::PipelineConfigHandle::new(
                crate::test_support::neutral_pipeline_config(),
            ),
            audio_sink: Arc::new(forge_audio::NullSink),
            event_bus: Arc::new(forge_events::test_support::NullPublisher),
            disabled_engines: std::collections::HashSet::new(),
            engine_gains: std::collections::HashMap::new(),
        };
        forge_speak_queue::spawn(forge_speak_queue::QueueConfig::default(), deps)
    }

    fn live_keys(speak: &SpeakQueueHandle) -> Vec<String> {
        let mut keys = speak
            .resolver_snapshot()
            .aliases()
            .iter()
            .map(|alias| alias.alias_key.clone())
            .collect::<Vec<_>>();
        keys.sort();
        keys
    }

    async fn wait_for_live_keys(speak: &SpeakQueueHandle, wanted: &[&str]) {
        tokio::time::timeout(HANG_GUARD, async {
            while live_keys(speak) != wanted {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the live alias set never reached the wanted keys");
    }

    mod erase {
        use super::*;

        #[tokio::test]
        async fn replaces_live_aliases_with_stored_ones() {
            let mut repo = MockVoiceAliasRepo::new();
            repo.expect_list()
                .returning(|| Ok(vec![alias("kick:7"), alias("twitch:2")]));
            let (speak, _events) = speak_queue(vec![alias("twitch:1"), alias("twitch:2")]);
            let reload = SpeakAliasReload::new(Arc::new(repo), speak.clone());

            reload
                .erase(PlatformId::Twitch, OffsetDateTime::UNIX_EPOCH)
                .await;

            wait_for_live_keys(&speak, &["kick:7", "twitch:2"]).await;
        }

        #[tokio::test]
        async fn keeps_live_aliases_when_reload_fails() {
            let mut repo = MockVoiceAliasRepo::new();
            repo.expect_list().returning(|| {
                Err(StorageError::Connection {
                    reason: "closed".to_owned(),
                })
            });
            let (speak, _events) = speak_queue(vec![alias("twitch:1")]);
            let reload = SpeakAliasReload::new(Arc::new(repo), speak.clone());

            reload
                .erase(PlatformId::Twitch, OffsetDateTime::UNIX_EPOCH)
                .await;
            speak
                .send(SpeakCommand::SetAlias(alias("barrier")))
                .await
                .expect("queue alive");

            wait_for_live_keys(&speak, &["barrier", "twitch:1"]).await;
        }
    }
}
