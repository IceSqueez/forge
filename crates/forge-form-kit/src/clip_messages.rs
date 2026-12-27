use forge_components::{fmt_bytes, tr};
use forge_soundboard::SoundboardError;
use forge_storage::{MediaRefusal, StorageError};

pub fn failure_message(error: &SoundboardError) -> String {
    match error {
        SoundboardError::ImportRefused(refusal) => refusal_message(refusal),
        SoundboardError::SourceMissing(name) => {
            tr!("soundboard_error_source_missing", name = name.as_str())
        }
        SoundboardError::ClipNotFound(_) => tr!("soundboard_error_clip_gone"),
        other => other.to_string(),
    }
}

pub(crate) fn storage_refusal_message(error: &StorageError) -> String {
    match error {
        StorageError::MediaRefused(refusal) => refusal_message(refusal),
        other => other.to_string(),
    }
}

pub fn refusal_message(refusal: &MediaRefusal) -> String {
    match refusal {
        MediaRefusal::Unsupported { label } => {
            tr!("soundboard_import_unsupported", file = label.as_str())
        }
        MediaRefusal::TypeMismatch {
            label,
            claimed,
            detected,
        } => tr!(
            "soundboard_import_type_mismatch",
            file = label.as_str(),
            named = claimed.as_str(),
            detected = detected.as_str()
        ),
        MediaRefusal::TooLarge {
            label, size, limit, ..
        } => {
            let size = fmt_bytes(*size);
            let limit = fmt_bytes(*limit);
            tr!(
                "soundboard_import_too_large",
                file = label.as_str(),
                size = size.as_str(),
                limit = limit.as_str()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_soundboard::SoundboardError;
    use forge_storage::{MediaFormat, MediaKind, MediaRefusal, StorageError};
    use rstest::rstest;

    use super::{failure_message, refusal_message};

    fn unsupported(label: &str) -> MediaRefusal {
        MediaRefusal::Unsupported {
            label: label.to_owned(),
        }
    }

    mod refusal_message {
        use super::*;

        #[rstest]
        #[case::unsupported(unsupported("notes.txt"), "soundboard_import_unsupported")]
        #[case::type_mismatch(
            MediaRefusal::TypeMismatch {
                label: "logo.mp3".to_owned(),
                claimed: MediaFormat::Mp3,
                detected: MediaFormat::Png,
            },
            "soundboard_import_type_mismatch",
        )]
        #[case::too_large(
            MediaRefusal::TooLarge {
                label: "huge.wav".to_owned(),
                size: 60 * 1024 * 1024,
                limit: 50 * 1024 * 1024,
                kind: MediaKind::Audio,
            },
            "soundboard_import_too_large",
        )]
        fn uses_key_matching_refusal(#[case] refusal: MediaRefusal, #[case] expected_key: &str) {
            assert_eq!(refusal_message(&refusal), expected_key);
        }
    }

    mod failure_message {
        use super::*;

        #[rstest]
        #[case::source_missing(
            SoundboardError::SourceMissing("Fanfare".to_owned()),
            "soundboard_error_source_missing"
        )]
        #[case::clip_gone(
            SoundboardError::ClipNotFound("01J0".to_owned()),
            "soundboard_error_clip_gone"
        )]
        #[case::import_refused(
            SoundboardError::ImportRefused(unsupported("notes.txt")),
            "soundboard_import_unsupported"
        )]
        fn uses_catalog_key_of_typed_reason(
            #[case] error: SoundboardError,
            #[case] expected_key: &str,
        ) {
            assert_eq!(failure_message(&error), expected_key);
        }

        #[test]
        fn falls_back_to_error_text_when_no_key_covers_reason() {
            let error = SoundboardError::Storage(StorageError::Connection {
                reason: "disk is busy".to_owned(),
            });

            assert_eq!(failure_message(&error), error.to_string());
        }
    }
}
