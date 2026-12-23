mod alias;
mod engine_voice;
mod language;
mod pcm;
mod voice;

pub use alias::{
    AliasId, AliasState, AssignmentStrategy, IgnoreProfile, SynthesisDefaults, VoiceAlias,
};
pub use engine_voice::EngineVoiceRef;
pub use language::LanguageCode;
pub use pcm::PcmBuffer;
pub use voice::{EngineId, Locale, TtsVoice, VoiceGender, VoiceId};

pub const ENGINE_OPTIONS_KEY: &str = "tts.engine_ids";
pub const VOICE_OPTIONS_PREFIX: &str = "tts.voices";
pub const ALIAS_OPTIONS_KEY: &str = "tts.alias_keys";
pub const ENGINE_VOICE_OPTIONS_KEY: &str = "tts.engine_voices";
