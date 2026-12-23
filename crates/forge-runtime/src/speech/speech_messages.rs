use forge_types::{MessageCode, MessageRef, VerbatimText};

const CORE_NAMESPACE: &str = "core";

const VOICE_ARG: &str = "voice";

pub(crate) const VOICE_NOT_ENGINE_VOICE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "voice_not_engine_voice");
pub(crate) const VOICE_NOT_INSTALLED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "voice_not_installed");

fn verbatim(text: impl Into<String>) -> VerbatimText {
    VerbatimText::new(text)
}

pub(crate) fn voice_not_engine_voice(voice: &str) -> MessageRef {
    MessageRef::new(VOICE_NOT_ENGINE_VOICE).with_arg(VOICE_ARG, verbatim(voice))
}

pub(crate) fn voice_not_installed(voice: &str) -> MessageRef {
    MessageRef::new(VOICE_NOT_INSTALLED).with_arg(VOICE_ARG, verbatim(voice))
}
