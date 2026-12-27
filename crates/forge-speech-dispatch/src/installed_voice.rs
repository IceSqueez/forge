use forge_speech_types::EngineVoiceRef;
use forge_types::MessageRef;

use crate::speak_dispatcher::VoiceDescriptor;
use crate::speech_messages;

pub fn installed_engine_voice(
    encoded: &str,
    voices: &[VoiceDescriptor],
) -> Result<EngineVoiceRef, MessageRef> {
    let voice = EngineVoiceRef::parse(encoded)
        .ok_or_else(|| speech_messages::voice_not_engine_voice(encoded))?;
    if !is_installed_in(&voice, voices) {
        return Err(speech_messages::voice_not_installed(&voice.to_string()));
    }
    Ok(voice)
}

fn is_installed_in(voice: &EngineVoiceRef, voices: &[VoiceDescriptor]) -> bool {
    voices
        .iter()
        .any(|installed| installed.engine_id == voice.engine_id && installed.id == voice.voice_id)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn installed(engine_id: &str, voice_id: &str) -> VoiceDescriptor {
        VoiceDescriptor {
            id: voice_id.to_owned(),
            name: voice_id.to_owned(),
            locale: "en-US".to_owned(),
            engine_id: engine_id.to_owned(),
        }
    }

    #[test]
    fn returns_voice_listed_in_catalog() {
        let catalog = [installed("piper", "decoy"), installed("sapi", "zira")];

        assert_eq!(
            installed_engine_voice("sapi/zira", &catalog),
            Ok(EngineVoiceRef::new("sapi", "zira"))
        );
    }

    #[test]
    fn rejects_value_that_is_not_engine_voice() {
        assert_eq!(
            installed_engine_voice("amy", &[installed("piper", "amy")]),
            Err(speech_messages::voice_not_engine_voice("amy"))
        );
    }

    #[rstest]
    #[case::voice_of_other_engine("piper/zira")]
    #[case::unknown_engine("espeak-ng/amy")]
    #[case::case_mismatch("piper/Amy")]
    #[case::longer_voice_id("piper/amy/x")]
    fn rejects_voice_absent_from_catalog(#[case] encoded: &str) {
        let catalog = [installed("piper", "amy"), installed("sapi", "zira")];

        assert_eq!(
            installed_engine_voice(encoded, &catalog),
            Err(speech_messages::voice_not_installed(encoded))
        );
    }

    #[test]
    fn rejects_every_voice_when_catalog_is_empty() {
        assert_eq!(
            installed_engine_voice("piper/amy", &[]),
            Err(speech_messages::voice_not_installed("piper/amy"))
        );
    }
}
