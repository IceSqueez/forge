use std::collections::HashMap;
use std::sync::Arc;

use forge_speech_types::PcmBuffer;

use super::{neutral_pipeline_config, pump_until};

pub type LiveAliases = forge_speak_queue::SpeakQueueHandle;

fn neutral_queue_deps(
    registry: forge_tts_core::TtsRegistry,
    aliases: Vec<forge_speech_types::VoiceAlias>,
) -> forge_speak_queue::QueueDeps {
    let resolver = forge_speak_queue::VoiceAliasResolver::new(
        aliases,
        forge_speech_types::AssignmentStrategy::DeterministicByName,
        forge_speech_types::IgnoreProfile::default(),
        forge_speech_types::SynthesisDefaults::default(),
    );
    forge_speak_queue::QueueDeps {
        registry,
        resolver,
        pipeline: forge_speak_queue::PipelineConfigHandle::new(neutral_pipeline_config()),
        audio_sink: Arc::new(forge_audio::NullSink),
        event_bus: Arc::new(forge_events::test_support::NullPublisher),
        disabled_engines: std::collections::HashSet::new(),
        engine_gains: HashMap::new(),
    }
}

pub fn speak_dispatcher_over(
    handle: forge_speak_queue::SpeakQueueHandle,
) -> Arc<dyn forge_speech_dispatch::SpeakDispatcher> {
    Arc::new(crate::speak_bridge::SpeakBridge::new(Arc::new(handle)))
}

pub fn spawn_speak_queue(
    aliases: Vec<forge_speech_types::VoiceAlias>,
) -> (
    forge_speak_queue::SpeakQueueHandle,
    forge_speak_queue::SpeakEventStream,
    LiveAliases,
) {
    let deps = neutral_queue_deps(forge_tts_core::TtsRegistry::new(), aliases);
    let (handle, stream) =
        forge_speak_queue::spawn(forge_speak_queue::QueueConfig::default(), deps);
    (handle.clone(), stream, handle)
}

pub fn spawn_speak_queue_never_listing(
    engines: impl IntoIterator<Item = forge_speech_types::EngineId>,
) -> forge_speak_queue::SpeakQueueHandle {
    let mut deps = neutral_queue_deps(forge_tts_core::TtsRegistry::new(), Vec::new());
    deps.disabled_engines = engines.into_iter().collect();
    let (handle, _events) =
        forge_speak_queue::spawn(forge_speak_queue::QueueConfig::default(), deps);
    handle
}

pub fn spawn_speak_queue_with_registry(
    registry: forge_tts_core::TtsRegistry,
) -> forge_speak_queue::SpeakQueueHandle {
    let deps = neutral_queue_deps(registry, Vec::new());
    let (handle, _events) =
        forge_speak_queue::spawn(forge_speak_queue::QueueConfig::default(), deps);
    handle
}

struct ListedVoices {
    id: forge_speech_types::EngineId,
    voices: Vec<forge_speech_types::TtsVoice>,
}

#[async_trait::async_trait]
impl forge_tts_core::TtsEngine for ListedVoices {
    fn engine_id(&self) -> &forge_speech_types::EngineId {
        &self.id
    }

    async fn list_voices(
        &self,
    ) -> Result<Vec<forge_speech_types::TtsVoice>, forge_tts_core::TtsError> {
        Ok(self.voices.clone())
    }

    async fn synthesize(
        &self,
        _request: forge_tts_core::SynthesisRequest,
    ) -> Result<PcmBuffer, forge_tts_core::TtsError> {
        Ok(PcmBuffer::new(vec![0i16; 8], 22_050, 1))
    }
}

struct ListedVoicesFactory(
    forge_speech_types::EngineId,
    Vec<forge_speech_types::TtsVoice>,
);

impl forge_tts_core::TtsEngineFactory for ListedVoicesFactory {
    fn engine_id(&self) -> forge_speech_types::EngineId {
        self.0.clone()
    }

    fn class(&self) -> forge_tts_core::EngineClass {
        forge_tts_core::EngineClass::Local
    }

    fn create(&self) -> Result<Box<dyn forge_tts_core::TtsEngine>, forge_tts_core::TtsError> {
        Ok(Box::new(ListedVoices {
            id: self.0.clone(),
            voices: self.1.clone(),
        }))
    }
}

pub fn spawn_speak_queue_listing(
    rt: &tokio::runtime::Runtime,
    engine: &forge_speech_types::EngineId,
    voices: Vec<forge_speech_types::TtsVoice>,
) -> forge_speak_queue::SpeakQueueHandle {
    let expected = voices.len();
    let mut registry = forge_tts_core::TtsRegistry::new();
    registry.register(Arc::new(ListedVoicesFactory(engine.clone(), voices)));
    let deps = neutral_queue_deps(registry, Vec::new());
    let (handle, _events) = rt.block_on(async {
        forge_speak_queue::spawn(forge_speak_queue::QueueConfig::default(), deps)
    });
    pump_until(rt, || handle.available_voices().len() == expected);
    handle
}

pub fn live_alias(
    resolver: &LiveAliases,
    viewer_id: &str,
) -> Option<forge_speech_types::VoiceAlias> {
    resolver
        .resolver_snapshot()
        .aliases()
        .iter()
        .find(|alias| alias.alias_key == viewer_id)
        .cloned()
}
