use forge_speech_types::EngineId;
use forge_tts_core::{ENGINE_ID_SAPI, TtsEngine, TtsEngineFactory, TtsError};

pub struct SapiEngineFactory;

impl TtsEngineFactory for SapiEngineFactory {
    fn engine_id(&self) -> forge_speech_types::EngineId {
        forge_speech_types::EngineId(forge_tts_core::ENGINE_ID_SAPI.into())
    }

    fn class(&self) -> forge_tts_core::EngineClass {
        forge_tts_core::EngineClass::System
    }

    fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
        Err(TtsError::EngineUnavailable {
            id: EngineId(ENGINE_ID_SAPI.into()),
            detail: "SAPI 5 is Windows-only".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_reports_engine_unavailable_off_windows() {
        assert!(matches!(
            SapiEngineFactory.create(),
            Err(TtsError::EngineUnavailable { .. })
        ));
    }
}
