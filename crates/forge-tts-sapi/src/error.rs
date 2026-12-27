use forge_speech_types::{EngineId, VoiceId};
use forge_tts_core::{ENGINE_ID_SAPI, ENGINE_SYNTHESIS_BUDGET, TtsError};

#[derive(Debug, thiserror::Error)]
pub(crate) enum SapiError {
    #[error("COM apartment initialization failed: HRESULT 0x{0:08x}")]
    ComInit(i32),

    #[error("voice catalog call {call} failed: HRESULT 0x{hr:08x}")]
    Catalog { call: &'static str, hr: i32 },

    #[error("voice token string from {call} is not valid UTF-16")]
    InvalidTokenString { call: &'static str },

    #[error("no SAPI 5 voices found")]
    NoCatalog,

    #[error("voice {0:?} is not installed")]
    VoiceNotFound(VoiceId),

    #[error("synthesis call {call} failed: HRESULT 0x{hr:08x}")]
    Synthesis { call: &'static str, hr: i32 },

    #[error("synthesis stopped past its deadline")]
    Timeout,

    #[error("the voice did not confirm that abandoned speech stopped")]
    VoiceStillBusy,
}

impl SapiError {
    pub(crate) fn catalog_call(call: &'static str) -> impl FnOnce(windows::core::Error) -> Self {
        move |error| Self::Catalog {
            call,
            hr: error.code().0,
        }
    }

    pub(crate) fn synthesis_call(call: &'static str) -> impl FnOnce(windows::core::Error) -> Self {
        move |error| Self::Synthesis {
            call,
            hr: error.code().0,
        }
    }
}

impl From<SapiError> for TtsError {
    fn from(error: SapiError) -> Self {
        let id = EngineId(ENGINE_ID_SAPI.into());
        match error {
            SapiError::VoiceNotFound(voice_id) => TtsError::InvalidVoice { id: voice_id },
            SapiError::Synthesis { .. } => TtsError::SynthesisFailed {
                id,
                detail: error.to_string(),
            },
            SapiError::Timeout => TtsError::timeout_after(ENGINE_SYNTHESIS_BUDGET),
            SapiError::ComInit(_)
            | SapiError::Catalog { .. }
            | SapiError::InvalidTokenString { .. }
            | SapiError::NoCatalog
            | SapiError::VoiceStillBusy => TtsError::EngineUnavailable {
                id,
                detail: error.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Kind {
        EngineUnavailable,
        InvalidVoice,
        SynthesisFailed,
        Unexpected,
    }

    fn kind_and_detail(error: TtsError) -> (Kind, String) {
        match error {
            TtsError::EngineUnavailable { id, detail } if id.0 == ENGINE_ID_SAPI => {
                (Kind::EngineUnavailable, detail)
            }
            TtsError::InvalidVoice { id } => (Kind::InvalidVoice, id.0),
            TtsError::SynthesisFailed { id, detail } if id.0 == ENGINE_ID_SAPI => {
                (Kind::SynthesisFailed, detail)
            }
            other => (Kind::Unexpected, other.to_string()),
        }
    }

    mod tts_error {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::voice_not_found(
            SapiError::VoiceNotFound(VoiceId("TTS_MS_EN-US_ZIRA".into())),
            Kind::InvalidVoice,
            "TTS_MS_EN-US_ZIRA"
        )]
        #[case::synthesis(
            SapiError::Synthesis {
                call: "ISpVoice::Speak",
                hr: 0x8004_5003_u32 as i32,
            },
            Kind::SynthesisFailed,
            "ISpVoice::Speak"
        )]
        #[case::catalog(
            SapiError::Catalog {
                call: "SpEnumTokens",
                hr: 0x8004_5039_u32 as i32,
            },
            Kind::EngineUnavailable,
            "SpEnumTokens"
        )]
        #[case::invalid_token_string(
            SapiError::InvalidTokenString {
                call: "ISpObjectToken::GetId",
            },
            Kind::EngineUnavailable,
            "ISpObjectToken::GetId"
        )]
        #[case::com_init(
            SapiError::ComInit(0x8001_0106_u32 as i32),
            Kind::EngineUnavailable,
            "80010106"
        )]
        #[case::no_catalog(SapiError::NoCatalog, Kind::EngineUnavailable, "voices")]
        #[case::voice_still_busy(
            SapiError::VoiceStillBusy,
            Kind::EngineUnavailable,
            "abandoned speech"
        )]
        fn maps_to_matching_variant_keeping_call_context(
            #[case] error: SapiError,
            #[case] expected_kind: Kind,
            #[case] expected_detail: &str,
        ) {
            let (kind, detail) = kind_and_detail(TtsError::from(error));

            assert_eq!(kind, expected_kind, "detail={detail:?}");
            assert!(
                detail.contains(expected_detail),
                "{detail:?} lacks {expected_detail:?}"
            );
        }

        #[test]
        fn timeout_reports_engine_synthesis_budget() {
            let mapped = TtsError::from(SapiError::Timeout);

            assert!(
                matches!(&mapped, TtsError::Timeout { ms } if u128::from(*ms) == ENGINE_SYNTHESIS_BUDGET.as_millis()),
                "{mapped:?}"
            );
        }
    }
}
