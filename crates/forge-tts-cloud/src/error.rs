use forge_speech_types::{EngineId, VoiceId};
use forge_tts_core::TtsError;
use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum CloudTtsError {
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    #[error("quota exhausted: {0}")]
    QuotaExceeded(String),
    #[error("rate limited; retry after {retry_after_secs}s")]
    RateLimited { retry_after_secs: u64 },
    #[error("voice not found: {0:?}")]
    VoiceNotFound(VoiceId),
    #[error("response could not be decoded: {0}")]
    Decode(String),
    #[error("request rejected: {0}")]
    Rejected(String),
    #[error("invalid endpoint: {0}")]
    InvalidEndpoint(String),
    #[error("request could not be signed: {0}")]
    Signing(String),
}

impl CloudTtsError {
    pub(crate) fn into_tts(self, engine: &str) -> TtsError {
        let id = EngineId(engine.into());
        match self {
            Self::Http(message) => TtsError::NetworkFailed(message),
            Self::Unauthorized(reason) | Self::Signing(reason) => TtsError::AuthFailed { reason },
            Self::QuotaExceeded(detail) => TtsError::QuotaExceeded { id, detail },
            Self::RateLimited { retry_after_secs } => TtsError::RateLimited { retry_after_secs },
            Self::VoiceNotFound(id) => TtsError::InvalidVoice { id },
            Self::Rejected(detail) | Self::Decode(detail) => {
                TtsError::SynthesisFailed { id, detail }
            }
            Self::InvalidEndpoint(detail) => TtsError::EngineUnavailable { id, detail },
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const ENGINE: &str = "cloud-engine";

    fn kind(error: &TtsError) -> &'static str {
        match error {
            TtsError::Timeout { .. } => "Timeout",
            TtsError::AuthFailed { .. } => "AuthFailed",
            TtsError::EngineUnavailable { .. } => "EngineUnavailable",
            TtsError::RateLimited { .. } => "RateLimited",
            TtsError::InvalidVoice { .. } => "InvalidVoice",
            TtsError::NetworkFailed(_) => "NetworkFailed",
            TtsError::Io(_) => "Io",
            TtsError::QuotaExceeded { .. } => "QuotaExceeded",
            TtsError::SynthesisFailed { .. } => "SynthesisFailed",
        }
    }

    mod into_tts {
        use super::*;

        #[rstest]
        #[case::http(CloudTtsError::Http("reset".into()), "NetworkFailed")]
        #[case::unauthorized(CloudTtsError::Unauthorized("bad key".into()), "AuthFailed")]
        #[case::signing(CloudTtsError::Signing("clock".into()), "AuthFailed")]
        #[case::quota(CloudTtsError::QuotaExceeded("monthly".into()), "QuotaExceeded")]
        #[case::rate_limited(CloudTtsError::RateLimited { retry_after_secs: 3 }, "RateLimited")]
        #[case::voice_not_found(CloudTtsError::VoiceNotFound(VoiceId("v".into())), "InvalidVoice")]
        #[case::decode(CloudTtsError::Decode("not wav".into()), "SynthesisFailed")]
        #[case::rejected(CloudTtsError::Rejected("HTTP 400".into()), "SynthesisFailed")]
        #[case::invalid_endpoint(
            CloudTtsError::InvalidEndpoint("query in path".into()),
            "EngineUnavailable"
        )]
        fn maps_to_engine_error(#[case] error: CloudTtsError, #[case] expected: &str) {
            assert_eq!(kind(&error.into_tts(ENGINE)), expected);
        }

        #[test]
        fn names_engine_in_quota_error() {
            let error = CloudTtsError::QuotaExceeded("monthly".into()).into_tts(ENGINE);

            assert!(
                matches!(&error, TtsError::QuotaExceeded { id, .. } if id.0 == ENGINE),
                "{error:?}"
            );
        }

        #[test]
        fn keeps_retry_hint_of_rate_limit() {
            let error = CloudTtsError::RateLimited {
                retry_after_secs: 7,
            }
            .into_tts(ENGINE);

            assert!(matches!(
                error,
                TtsError::RateLimited {
                    retry_after_secs: 7
                }
            ));
        }
    }
}
