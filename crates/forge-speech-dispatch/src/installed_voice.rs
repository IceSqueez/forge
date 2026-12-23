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
