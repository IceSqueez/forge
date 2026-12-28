use forge_speech_types::EngineId;
use forge_tts_core::{ENGINE_ID_ESPEAK_NG, TtsError};

#[derive(Debug, thiserror::Error)]
pub(crate) enum EspeakError {
    #[error("espeak-ng binary not found on PATH")]
    BinaryNotFound,

    #[error("espeak-ng is unusable: {0}")]
    VersionProbeFailed(String),

    #[error("espeak-ng exited with error: {0}")]
    SubprocessFailed(String),

    #[error("espeak-ng could not list voices: {0}")]
    VoiceListingFailed(String),

    #[error("espeak-ng produced audio that is not 16-bit PCM WAV")]
    UnsupportedAudio,

    #[error("espeak-ng did not finish within {ms} ms")]
    Timeout { ms: u64 },

    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl From<EspeakError> for TtsError {
    fn from(e: EspeakError) -> Self {
        match e {
            EspeakError::BinaryNotFound => TtsError::EngineUnavailable {
                id: EngineId(ENGINE_ID_ESPEAK_NG.into()),
                detail: e.to_string(),
            },
            EspeakError::VersionProbeFailed(detail) => TtsError::EngineUnavailable {
                id: EngineId(ENGINE_ID_ESPEAK_NG.into()),
                detail,
            },
            EspeakError::SubprocessFailed(detail) => TtsError::SynthesisFailed {
                id: EngineId(ENGINE_ID_ESPEAK_NG.into()),
                detail,
            },
            EspeakError::VoiceListingFailed(detail) => TtsError::EngineUnavailable {
                id: EngineId(ENGINE_ID_ESPEAK_NG.into()),
                detail,
            },
            EspeakError::UnsupportedAudio => TtsError::SynthesisFailed {
                id: EngineId(ENGINE_ID_ESPEAK_NG.into()),
                detail: "espeak-ng produced audio that is not 16-bit PCM WAV".into(),
            },
            EspeakError::Timeout { ms } => TtsError::Timeout { ms },
            EspeakError::Io(io_err) => TtsError::Io(io_err),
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
                TtsError::Io(_) => "Io",
                _ => "other",
            }
        }

        #[test]
        fn maps_every_failure_to_matching_variant() {
            let failures = [
                EspeakError::BinaryNotFound,
                EspeakError::VersionProbeFailed("exit 3".into()),
                EspeakError::VoiceListingFailed("exit 1".into()),
                EspeakError::SubprocessFailed("unknown voice".into()),
                EspeakError::UnsupportedAudio,
                EspeakError::Timeout { ms: 5_000 },
                EspeakError::Io(std::io::Error::other("pipe")),
            ];

            let mapped: Vec<&str> = failures
                .into_iter()
                .map(|error| variant(&TtsError::from(error)))
                .collect();

            assert_eq!(
                mapped,
                [
                    "EngineUnavailable",
                    "EngineUnavailable",
                    "EngineUnavailable",
                    "SynthesisFailed",
                    "SynthesisFailed",
                    "Timeout",
                    "Io",
                ]
            );
        }

        #[test]
        fn subprocess_failure_keeps_stderr_as_detail() {
            let mapped = TtsError::from(EspeakError::SubprocessFailed("unknown voice xx".into()));
            assert!(
                matches!(&mapped, TtsError::SynthesisFailed { detail, .. } if detail == "unknown voice xx"),
                "{mapped:?}"
            );
        }
    }
}
