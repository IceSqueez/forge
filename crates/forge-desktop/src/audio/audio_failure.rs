use forge_audio::AudioError;
use forge_speak_queue::vocabulary::messages;
use forge_speak_queue::{FilterMappingError, SpeakError};
use forge_tts_core::TtsError;
use forge_types::{MessageRef, UpstreamDetail};

use crate::shared::repo_failure::{RepoFailure, VALUE_REJECTED};

pub(crate) fn audio_failure(error: AudioError) -> RepoFailure {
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
