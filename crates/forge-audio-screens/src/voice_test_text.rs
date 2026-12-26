use forge_components::tr;
use forge_speak_queue::{Priority, RequestId, SpeakRequest};
use forge_speech_types::{EngineId, VoiceId};
use forge_storage::DEFAULT_LONGER_THAN_MAX_CHARS;
use forge_tts_pipeline::EmoteTokenSet;

pub(crate) const VOICE_TEST_TEXT_MAX_CHARS: usize = DEFAULT_LONGER_THAN_MAX_CHARS as usize;

pub(crate) fn default_voice_test_text() -> String {
    tr!("tts_voice_test_text_default")
}

pub(crate) fn voice_test_text_too_long(field: &str) -> bool {
    field.trim().chars().count() > VOICE_TEST_TEXT_MAX_CHARS
}

pub(crate) fn spoken_voice_test_text(field: &str, default: &str) -> String {
    let text = field.trim();
    if text.is_empty() {
        return default.to_owned();
    }
    text.chars().take(VOICE_TEST_TEXT_MAX_CHARS).collect()
}

pub(crate) fn stored_voice_test_text(field: &str, default: &str) -> Option<String> {
    Some(spoken_voice_test_text(field, default)).filter(|text| text != default)
}

pub(crate) fn voice_preview_request(
    text: String,
    viewer_id: String,
    viewer_name: String,
    voice: Option<(EngineId, VoiceId)>,
) -> SpeakRequest {
    let (engine_override, voice_override) = voice.unzip();
    SpeakRequest {
        request_id: RequestId::new(),
        viewer_id,
        viewer_name,
        text,
        priority: Priority::High,
        engine_override,
        voice_override,
        source_event_id: None,
        is_reward: false,
        target: None,
        message_emotes: EmoteTokenSet::default(),
    }
}
