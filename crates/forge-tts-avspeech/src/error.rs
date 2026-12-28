use forge_speech_types::EngineId;
use forge_tts_core::{ENGINE_ID_AVSPEECH_STORED_AS_NSSPEECH, ENGINE_SYNTHESIS_BUDGET, TtsError};

#[derive(Debug, thiserror::Error)]
pub(crate) enum AvSpeechError {
    #[error("no AVSpeech voices installed")]
    NoCatalog,

    #[error("synthesis timed out without audio")]
    Timeout,

    #[error("AVSpeech produced no audio")]
    NoAudio,

    #[error("voice {0:?} is not installed")]
    InvalidVoice(forge_speech_types::VoiceId),
}

impl From<AvSpeechError> for TtsError {
    fn from(e: AvSpeechError) -> Self {
        match e {
            AvSpeechError::NoCatalog => TtsError::EngineUnavailable {
                id: EngineId(ENGINE_ID_AVSPEECH_STORED_AS_NSSPEECH.into()),
                detail: "no AVSpeech voices installed".into(),
            },
            AvSpeechError::Timeout => TtsError::timeout_after(ENGINE_SYNTHESIS_BUDGET),
            AvSpeechError::NoAudio => TtsError::SynthesisFailed {
                id: EngineId(ENGINE_ID_AVSPEECH_STORED_AS_NSSPEECH.into()),
                detail: e.to_string(),
            },
            AvSpeechError::InvalidVoice(id) => TtsError::InvalidVoice { id },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod tts_error {
        use super::*;

        fn variant(error: &TtsError) -> &'static str {
            match error {
                TtsError::EngineUnavailable { .. } => "EngineUnavailable",
                TtsError::SynthesisFailed { .. } => "SynthesisFailed",
                TtsError::Timeout { .. } => "Timeout",
                TtsError::InvalidVoice { .. } => "InvalidVoice",
                _ => "other",
            }
        }

        #[test]
        fn maps_every_failure_to_matching_variant() {
            let failures = [
                AvSpeechError::NoCatalog,
                AvSpeechError::Timeout,
                AvSpeechError::NoAudio,
                AvSpeechError::InvalidVoice(forge_speech_types::VoiceId("missing".into())),
            ];

            let mapped: Vec<&str> = failures
                .into_iter()
                .map(|error| variant(&TtsError::from(error)))
                .collect();

            assert_eq!(
                mapped,
                [
                    "EngineUnavailable",
                    "Timeout",
                    "SynthesisFailed",
                    "InvalidVoice"
                ]
            );
        }

        #[test]
        fn timeout_reports_engine_synthesis_budget() {
            let mapped = TtsError::from(AvSpeechError::Timeout);
            let expected_ms =
                u64::try_from(ENGINE_SYNTHESIS_BUDGET.as_millis()).unwrap_or(u64::MAX);
            assert!(
                matches!(mapped, TtsError::Timeout { ms } if ms == expected_ms),
                "{mapped:?}"
            );
        }
    }
}
