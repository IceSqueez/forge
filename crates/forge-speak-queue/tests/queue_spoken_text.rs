#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_speak_queue::{
    PipelineConfigHandle, QueueConfig, SpeakCommand, SpeakEvent, SpeakEventStream,
    SpeakQueueHandle, build_config,
};
use forge_speech_types::{AssignmentStrategy, EngineId, PcmBuffer, TtsVoice, VoiceGender, VoiceId};
use forge_storage::{TtsPipelineSettings, UrlMode};
use forge_tts_core::{SynthesisRequest, TtsEngine, TtsEngineFactory, TtsError, TtsRegistry};
use forge_types::{MessageArg, MessageRef, VerbatimText};

use rstest::rstest;

use crate::common::{make_deps, recording_sink, request, request_with_overrides, wait_for};

const ENGINE: &str = "scripted";
const VOICE: &str = "only-voice";

type Failure = fn() -> TtsError;

struct ScriptedEngine {
    id: EngineId,
    voices: Vec<TtsVoice>,
    spoken: Arc<Mutex<Vec<String>>>,
    failure: Option<Failure>,
}

#[async_trait]
impl TtsEngine for ScriptedEngine {
    fn engine_id(&self) -> &EngineId {
        &self.id
    }
    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        Ok(self.voices.clone())
    }
    async fn synthesize(&self, req: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
        if let Some(failure) = self.failure {
            return Err(failure());
        }
        self.spoken.lock().unwrap().push(req.text);
        Ok(PcmBuffer::new(vec![0i16; 8], 22_050, 1))
    }
}

struct ScriptedFactory {
    voices: Vec<TtsVoice>,
    spoken: Arc<Mutex<Vec<String>>>,
    failure: Option<Failure>,
}

impl TtsEngineFactory for ScriptedFactory {
    fn engine_id(&self) -> EngineId {
        EngineId(ENGINE.into())
    }

    fn class(&self) -> forge_tts_core::EngineClass {
        forge_tts_core::EngineClass::Local
    }
    fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
        Ok(Box::new(ScriptedEngine {
            id: EngineId(ENGINE.into()),
            voices: self.voices.clone(),
            spoken: Arc::clone(&self.spoken),
            failure: self.failure,
        }))
    }
}

fn voice_in(locale: &str) -> TtsVoice {
    TtsVoice {
        id: VoiceId(VOICE.into()),
        name: VOICE.into(),
        locale: locale.into(),
        gender: VoiceGender::Neutral,
        engine_id: EngineId(ENGINE.into()),
        is_neural: false,
        sample_rate_hint: 22_050,
    }
}

fn spawn_queue(
    locale: &str,
    failure: Option<Failure>,
) -> (SpeakQueueHandle, SpeakEventStream, Arc<Mutex<Vec<String>>>) {
    let spoken = Arc::new(Mutex::new(Vec::new()));
    let mut registry = TtsRegistry::new();
    registry.register(Arc::new(ScriptedFactory {
        voices: vec![voice_in(locale)],
        spoken: Arc::clone(&spoken),
        failure,
    }));
    let (sink, _plays) = recording_sink();
    let mut deps = make_deps(
        registry,
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    let settings = TtsPipelineSettings {
        output_read_display_name_first: true,
        url_mode: UrlMode::Replace,
        ..TtsPipelineSettings::default()
    };
    deps.pipeline = PipelineConfigHandle::new(build_config(&[], &settings).dropping_invalid().0);
    let (handle, stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
    (handle, stream, spoken)
}

async fn first_failure(stream: &mut SpeakEventStream) -> MessageRef {
    let failure = Mutex::new(None);
    wait_for(stream, |event| {
        if let SpeakEvent::Failed { message, .. } = event {
            *failure.lock().unwrap() = Some(message.clone());
            return true;
        }
        false
    })
    .await;
    failure.into_inner().unwrap().unwrap()
}

#[rstest]
#[case::ukrainian_voice("uk-UA", "nova каже: look посилання")]
#[case::english_voice("en-US", "nova says: look link")]
#[case::unlocalized_voice_falls_back_to_english("de-DE", "nova says: look link")]
#[tokio::test]
async fn spoken_words_follow_chosen_voice_language(#[case] locale: &str, #[case] expected: &str) {
    let (handle, mut stream, spoken) = spawn_queue(locale, None);
    handle
        .send(SpeakCommand::Enqueue(request(
            "nova",
            "look https://example.com",
        )))
        .await
        .unwrap();
    wait_for(&mut stream, |event| {
        matches!(event, SpeakEvent::Finished { .. })
    })
    .await;

    assert_eq!(*spoken.lock().unwrap(), vec![expected.to_owned()]);
}

#[tokio::test]
async fn engine_synthesis_failure_reaches_feed_as_coded_message() {
    let (handle, mut stream, _spoken) = spawn_queue(
        "en-US",
        Some(|| TtsError::SynthesisFailed {
            id: EngineId(ENGINE.into()),
            detail: "model crashed".into(),
        }),
    );
    handle
        .send(SpeakCommand::Enqueue(request("nova", "hello")))
        .await
        .unwrap();

    let message = first_failure(&mut stream).await;

    assert_eq!(message.code().to_string(), "speak.synthesis_failed");
}

#[tokio::test]
async fn forcing_unregistered_engine_fails_naming_engine() {
    let (handle, mut stream, _spoken) = spawn_queue("en-US", None);
    handle
        .send(SpeakCommand::Enqueue(request_with_overrides(
            "nova",
            Some("ghost"),
            Some("any-voice"),
        )))
        .await
        .unwrap();

    let message = first_failure(&mut stream).await;

    assert_eq!(
        (message.code().to_string(), message.arg("engine").cloned()),
        (
            "speak.engine_not_registered".to_owned(),
            Some(MessageArg::Verbatim(VerbatimText::new("ghost"))),
        )
    );
}
