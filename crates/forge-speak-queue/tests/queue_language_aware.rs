#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]
use std::sync::Arc;
use std::time::Duration;

use forge_events::Event;
use forge_speak_queue::{
    PipelineConfigHandle, QueueConfig, SpeakCommand, SpeakEvent, SpeakEventStream,
    SpeakQueueHandle, SpeakRequest,
};
use forge_speech_types::AssignmentStrategy;
use forge_speech_types::{EngineId, TtsVoice, VoiceGender, VoiceId};
use forge_tts_core::TtsRegistry;
use forge_tts_pipeline::{OutputConfig, PipelineConfig};
use rstest::rstest;

use crate::common::{FakeFactory, make_deps, outcome_of, recording_bus, recording_sink, request};
use forge_events::test_support::CapturingPublisher;

const ENGINE: &str = "poly";
const SPEAK_STARTED: &str = "speak.started";
const REPORTED_CONFIDENCE_FLOOR: f64 = 0.65;
const DETECTOR_BUILD_HANG_GUARD: Duration = Duration::from_secs(120);

const UKRAINIAN: &str = "добрий вечір, як ваші справи сьогодні";
const ENGLISH: &str = "good evening everyone, how is the stream going tonight";

fn localized_voice(id: &str, locale: &str) -> TtsVoice {
    TtsVoice {
        id: VoiceId(id.into()),
        name: id.into(),
        locale: locale.into(),
        gender: VoiceGender::Neutral,
        engine_id: EngineId(ENGINE.into()),
        is_neural: false,
        sample_rate_hint: 22_050,
    }
}

fn config_with(language_aware_voice: bool) -> PipelineConfig {
    PipelineConfig {
        output: OutputConfig {
            language_aware_voice,
            ..crate::common::neutral_output()
        },
        ..crate::common::neutral_pipeline()
    }
}

fn spawn_bilingual_queue(
    language_aware_voice: bool,
) -> (
    SpeakQueueHandle,
    SpeakEventStream,
    Arc<CapturingPublisher>,
    PipelineConfigHandle,
) {
    let voices = vec![
        localized_voice("poly-en", "en-US"),
        localized_voice("poly-uk", "uk-UA"),
    ];
    let mut registry = TtsRegistry::new();
    registry.register(Arc::new(FakeFactory {
        id: ENGINE.into(),
        voices,
    }));

    let (sink, _plays) = recording_sink();
    let mut deps = make_deps(
        registry,
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    deps.pipeline = PipelineConfigHandle::new(config_with(language_aware_voice));
    let pipeline = deps.pipeline.clone();
    let (deps, bus) = recording_bus(deps);

    let (handle, stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
    (handle, stream, bus, pipeline)
}

fn language_of_last_started(bus: &CapturingPublisher, text: &str) -> Event {
    bus.of_kind(SPEAK_STARTED)
        .into_iter()
        .rfind(|e| e.payload["text"].as_str() == Some(text) && e.payload["voice_id"].is_string())
        .unwrap_or_else(|| panic!("no resolved speak.started for {text:?}"))
}

async fn speak_and_settle(
    handle: &SpeakQueueHandle,
    stream: &mut SpeakEventStream,
    req: SpeakRequest,
) {
    let id = req.request_id.clone();
    handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    let outcome = outcome_of(stream, &id).await;
    assert!(
        matches!(outcome, SpeakEvent::Finished { .. }),
        "the request did not finish: {outcome:?}"
    );
}

async fn narrowed_voice_for(
    handle: &SpeakQueueHandle,
    stream: &mut SpeakEventStream,
    bus: &CapturingPublisher,
    text: &str,
) -> (String, String, f64) {
    tokio::time::timeout(DETECTOR_BUILD_HANG_GUARD, handle.language_detector_ready())
        .await
        .expect("the language detector was never built")
        .unwrap();
    speak_and_settle(handle, stream, request("nova", text)).await;
    bus.of_kind(SPEAK_STARTED)
        .iter()
        .filter(|e| e.payload["text"].as_str() == Some(text))
        .find_map(|e| {
            Some((
                e.payload["detected_language"].as_str()?.to_owned(),
                e.payload["voice_id"].as_str()?.to_owned(),
                e.payload["language_confidence"].as_f64()?,
            ))
        })
        .unwrap_or_else(|| panic!("no speak.started for {text:?} reported a detected language"))
}

mod detected_language {
    use super::*;

    #[rstest]
    #[case::ukrainian(UKRAINIAN, "uk", "poly-uk")]
    #[case::english(ENGLISH, "en", "poly-en")]
    #[tokio::test]
    async fn picks_voice_speaking_it(
        #[case] text: &str,
        #[case] expected_language: &str,
        #[case] expected_voice: &str,
    ) {
        let (handle, mut stream, bus, _pipeline) = spawn_bilingual_queue(true);

        let (language, voice, _) = narrowed_voice_for(&handle, &mut stream, &bus, text).await;

        assert_eq!(
            (language.as_str(), voice.as_str()),
            (expected_language, expected_voice)
        );
    }

    #[tokio::test]
    async fn switches_voice_with_message_language_for_same_viewer() {
        let (handle, mut stream, bus, _pipeline) = spawn_bilingual_queue(true);
        narrowed_voice_for(&handle, &mut stream, &bus, UKRAINIAN).await;

        let (_, voice, _) = narrowed_voice_for(&handle, &mut stream, &bus, ENGLISH).await;

        assert_eq!(
            voice, "poly-en",
            "the same viewer must switch voices with the message language"
        );
    }

    #[tokio::test]
    async fn reports_confidence_at_or_above_floor() {
        let (handle, mut stream, bus, _pipeline) = spawn_bilingual_queue(true);

        let (_, _, confidence) = narrowed_voice_for(&handle, &mut stream, &bus, UKRAINIAN).await;

        assert!(
            confidence >= REPORTED_CONFIDENCE_FLOOR,
            "a reported detection must clear the confidence floor, got {confidence}"
        );
    }
}

mod language_aware_preset {
    use super::*;

    #[tokio::test]
    async fn reports_no_language_when_off() {
        let (handle, mut stream, bus, _pipeline) = spawn_bilingual_queue(false);

        speak_and_settle(&handle, &mut stream, request("nova", UKRAINIAN)).await;

        assert!(
            language_of_last_started(&bus, UKRAINIAN).payload["detected_language"].is_null(),
            "the preset is off, so nothing may be detected"
        );
    }

    #[tokio::test]
    async fn builds_detector_when_switched_on_live() {
        let (handle, mut stream, bus, pipeline) = spawn_bilingual_queue(false);

        pipeline.swap(config_with(true));
        speak_and_settle(&handle, &mut stream, request("nova", ENGLISH)).await;
        let (language, _, _) = narrowed_voice_for(&handle, &mut stream, &bus, UKRAINIAN).await;

        assert_eq!(
            language, "uk",
            "flipping the preset on must build a detector"
        );
    }

    #[tokio::test]
    async fn stops_reporting_language_when_switched_off_live() {
        let (handle, mut stream, bus, pipeline) = spawn_bilingual_queue(true);
        narrowed_voice_for(&handle, &mut stream, &bus, UKRAINIAN).await;

        pipeline.swap(config_with(false));
        speak_and_settle(&handle, &mut stream, request("nova", ENGLISH)).await;

        assert!(
            language_of_last_started(&bus, ENGLISH).payload["detected_language"].is_null(),
            "flipping the preset back off must stop reporting a language"
        );
    }
}
