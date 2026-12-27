use forge_audio::AudioError;
use forge_speak_queue::vocabulary::messages;
use forge_speak_queue::{FilterMappingError, SpeakError};
use forge_tts_core::TtsError;
use forge_types::{MessageRef, UpstreamDetail};

use forge_ui_base::{RepoFailure, VALUE_REJECTED};

pub fn audio_failure(error: AudioError) -> RepoFailure {
    RepoFailure::shown(messages::audio_failure(&error), error)
}

pub(crate) fn tts_failure(error: TtsError) -> RepoFailure {
    RepoFailure::shown(messages::tts_failure(&error), error)
}

pub(crate) fn speak_failure(error: SpeakError) -> RepoFailure {
    RepoFailure::shown(messages::queue_failure(&error), error)
}

pub(crate) fn filter_mapping_failure(error: FilterMappingError) -> RepoFailure {
    RepoFailure::shown(
        MessageRef::new(VALUE_REJECTED)
            .with_detail(UpstreamDetail::from_redacted(error.to_string())),
        error,
    )
}

#[cfg(test)]
mod tests {
    use forge_speak_queue::FilterMappingError;
    use forge_storage::Language;
    use forge_tts_pipeline::CompiledPattern;

    use super::filter_mapping_failure;
    use crate::test_support::install_language;

    #[test]
    fn rejected_skip_regex_shows_its_pattern_beside_message() {
        install_language(Language::En);
        let error = FilterMappingError::InvalidSkipRegex {
            index: 3,
            pattern: "broken(".to_owned(),
            source: CompiledPattern::new("broken(").unwrap_err(),
        };

        let failure = filter_mapping_failure(error);

        assert!(failure.text().contains("broken("), "{}", failure.text());
    }
}
