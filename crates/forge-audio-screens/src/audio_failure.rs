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
    use forge_audio::AudioError;
    use forge_speak_queue::{FilterMappingError, SpeakError};
    use forge_storage::Language;
    use forge_tts_core::TtsError;
    use forge_tts_pipeline::CompiledPattern;
    use forge_ui_base::RepoFailure;
    use rstest::rstest;

    use super::{audio_failure, filter_mapping_failure, speak_failure, tts_failure};
    use crate::test_support::install_language;

    #[rstest]
    #[case::audio_no_default_device(
        || audio_failure(AudioError::NoDefaultDevice),
        AudioError::NoDefaultDevice.to_string(),
        "No audio output device is available."
    )]
    #[case::speak_actor_gone(
        || speak_failure(SpeakError::ActorGone),
        SpeakError::ActorGone.to_string(),
        "The speech queue has stopped."
    )]
    fn shows_fixed_message_keeping_cause_for_log(
        #[case] present: fn() -> RepoFailure,
        #[case] cause: String,
        #[case] expected: &str,
    ) {
        install_language(Language::En);

        let failure = present();

        assert_eq!(
            (failure.text(), cause.contains(&failure.to_string())),
            (expected.to_owned(), true),
            "{cause}"
        );
    }

    #[rstest]
    #[case::tts(
        || tts_failure(TtsError::AuthFailed {
            reason: "key expired".to_owned(),
        }),
        "key expired"
    )]
    #[case::audio(|| audio_failure(AudioError::Host("alsa busy".to_owned())), "alsa busy")]
    fn actionable_failure_shows_its_detail_beside_message(
        #[case] failure: fn() -> RepoFailure,
        #[case] detail: &str,
    ) {
        install_language(Language::En);

        let text = failure().text();

        assert!(text.contains(detail), "{text}");
    }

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
