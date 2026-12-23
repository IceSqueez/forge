use forge_types::{MessageCatalog, MessageCode, MessageRef, VerbatimText};

const CORE_NAMESPACE: &str = "core";

const VOICE_ARG: &str = "voice";

pub(crate) const VOICE_NOT_ENGINE_VOICE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "voice_not_engine_voice");
pub(crate) const VOICE_NOT_INSTALLED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "voice_not_installed");

pub(crate) const SPEECH_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: CORE_NAMESPACE,
    codes: &[VOICE_NOT_ENGINE_VOICE, VOICE_NOT_INSTALLED],
    en_ftl: include_str!("../../locales/en/core/speech.ftl"),
    uk_ftl: include_str!("../../locales/uk/core/speech.ftl"),
};

fn verbatim(text: impl Into<String>) -> VerbatimText {
    VerbatimText::new(text)
}

pub(crate) fn voice_not_engine_voice(voice: &str) -> MessageRef {
    MessageRef::new(VOICE_NOT_ENGINE_VOICE).with_arg(VOICE_ARG, verbatim(voice))
}

pub(crate) fn voice_not_installed(voice: &str) -> MessageRef {
    MessageRef::new(VOICE_NOT_INSTALLED).with_arg(VOICE_ARG, verbatim(voice))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::catalog_parity::assert_localizes_exactly;

    #[test]
    fn the_speech_catalog_localizes_exactly_its_constructors_with_their_variables() {
        assert_localizes_exactly(
            &SPEECH_MESSAGES,
            &[voice_not_engine_voice("v"), voice_not_installed("v")],
        );
    }
}
