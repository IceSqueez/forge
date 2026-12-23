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
    fn a_displayed_voice_reads_back_as_the_same_installed_voice() {
        for (engine_id, voice_id) in [
            ("piper", "en_US-amy-medium"),
            ("piper", "en/US/amy"),
            ("sapi", "Microsoft Zira Desktop"),
            ("nsspeech", "com.apple.voice.compact.uk-UA.Lesya"),
        ] {
            let voice = EngineVoiceRef::new(engine_id, voice_id);
            let catalog = [installed("piper", "decoy"), installed(engine_id, voice_id)];

            let read_back = installed_engine_voice(&voice.to_string(), &catalog);

            assert_eq!(read_back, Ok(voice), "{engine_id} / {voice_id}");
        }
    }

    #[test]
    fn surrounding_whitespace_is_ignored_when_reading_a_voice() {
        let catalog = [installed("piper", "amy")];

        let read_back = installed_engine_voice("  piper/amy \t", &catalog);

        assert_eq!(read_back, Ok(EngineVoiceRef::new("piper", "amy")));
    }

    #[test]
    fn a_value_without_both_an_engine_and_a_voice_is_not_an_engine_voice() {
        let catalog = [installed("piper", "amy")];
        for encoded in ["", "   ", "amy", "/", "/amy", "piper/", " /amy"] {
            let result = installed_engine_voice(encoded, &catalog);

            assert_eq!(
                result,
                Err(speech_messages::voice_not_engine_voice(encoded)),
                "{encoded:?}"
            );
        }
    }

    #[test]
    fn a_voice_absent_from_the_catalog_is_not_installed() {
        let catalog = [installed("piper", "amy"), installed("sapi", "zira")];
        for encoded in ["piper/zira", "espeak-ng/amy", "piper/Amy", "piper/amy/x"] {
            let result = installed_engine_voice(encoded, &catalog);

            assert_eq!(
                result,
                Err(speech_messages::voice_not_installed(encoded)),
                "{encoded:?}"
            );
        }
    }

    #[test]
    fn no_voice_is_installed_while_the_catalog_is_empty() {
        let result = installed_engine_voice("piper/amy", &[]);

        assert_eq!(
            result,
            Err(speech_messages::voice_not_installed("piper/amy"))
        );
    }
}
