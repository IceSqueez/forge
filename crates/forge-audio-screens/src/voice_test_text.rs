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

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const DEFAULT: &str = "Default text.";
    const EDITED: &str = "Привіт, 7 слів.";

    fn at_limit() -> String {
        "є".repeat(VOICE_TEST_TEXT_MAX_CHARS)
    }

    fn past_limit() -> String {
        format!("{}є", at_limit())
    }

    mod spoken {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::mixed_whitespace(" \n\t ")]
        fn reads_default_when_field_is_blank(#[case] field: &str) {
            assert_eq!(spoken_voice_test_text(field, DEFAULT), DEFAULT);
        }

        #[test]
        fn trims_outer_whitespace() {
            assert_eq!(
                spoken_voice_test_text(&format!(" {EDITED} "), DEFAULT),
                EDITED
            );
        }

        #[test]
        fn keeps_text_at_limit_whole() {
            assert_eq!(spoken_voice_test_text(&at_limit(), DEFAULT), at_limit());
        }

        #[test]
        fn truncates_text_past_limit_to_limit() {
            assert_eq!(spoken_voice_test_text(&past_limit(), DEFAULT), at_limit());
        }
    }

    mod stored {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::mixed_whitespace(" \n\t ")]
        fn stores_nothing_when_field_is_blank(#[case] field: &str) {
            assert_eq!(stored_voice_test_text(field, DEFAULT), None);
        }

        #[rstest]
        #[case::exact(DEFAULT.to_owned())]
        #[case::padded(format!("  {DEFAULT}\n"))]
        fn stores_nothing_when_text_is_unedited_default(#[case] field: String) {
            assert_eq!(stored_voice_test_text(&field, DEFAULT), None);
        }

        #[test]
        fn stores_edited_text_without_outer_whitespace() {
            assert_eq!(
                stored_voice_test_text(&format!(" {EDITED} "), DEFAULT),
                Some(EDITED.to_owned())
            );
        }

        #[test]
        fn truncates_text_past_limit_to_limit() {
            assert_eq!(
                stored_voice_test_text(&past_limit(), DEFAULT),
                Some(at_limit())
            );
        }
    }

    mod too_long {
        use super::*;

        #[rstest]
        #[case::at_limit(at_limit(), false)]
        #[case::one_past_limit(past_limit(), true)]
        fn counts_characters_not_bytes(#[case] field: String, #[case] expected: bool) {
            assert_eq!(voice_test_text_too_long(&field), expected);
        }
    }
}
