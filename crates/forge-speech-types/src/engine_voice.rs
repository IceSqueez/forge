use std::fmt;

const ENGINE_VOICE_SEPARATOR: char = '/';

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineVoiceRef {
    pub engine_id: String,
    pub voice_id: String,
}

impl EngineVoiceRef {
    pub fn new(engine_id: impl Into<String>, voice_id: impl Into<String>) -> Self {
        Self {
            engine_id: engine_id.into(),
            voice_id: voice_id.into(),
        }
    }

    pub fn parse(encoded: &str) -> Option<Self> {
        let (engine_id, voice_id) = encoded.trim().split_once(ENGINE_VOICE_SEPARATOR)?;
        if engine_id.is_empty() || voice_id.is_empty() {
            return None;
        }
        Some(Self::new(engine_id, voice_id))
    }
}

impl fmt::Display for EngineVoiceRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{ENGINE_VOICE_SEPARATOR}{}",
            self.engine_id, self.voice_id
        )
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod parse {
        use super::*;

        #[rstest]
        #[case::plain("piper", "en_US-amy-medium")]
        #[case::slash_in_voice("piper", "en/US/amy")]
        #[case::spaces_in_voice("sapi", "Microsoft Zira Desktop")]
        #[case::dotted_voice("nsspeech", "com.apple.voice.compact.uk-UA.Lesya")]
        fn reads_back_displayed_voice(#[case] engine_id: &str, #[case] voice_id: &str) {
            let voice = EngineVoiceRef::new(engine_id, voice_id);
            assert_eq!(EngineVoiceRef::parse(&voice.to_string()), Some(voice));
        }

        #[test]
        fn ignores_surrounding_whitespace() {
            assert_eq!(
                EngineVoiceRef::parse("  piper/amy \t"),
                Some(EngineVoiceRef::new("piper", "amy"))
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::no_separator("amy")]
        #[case::lone_separator("/")]
        #[case::no_engine("/amy")]
        #[case::no_voice("piper/")]
        #[case::padded_no_engine(" /amy")]
        fn rejects_value_without_engine_and_voice(#[case] encoded: &str) {
            assert_eq!(EngineVoiceRef::parse(encoded), None);
        }
    }
}
