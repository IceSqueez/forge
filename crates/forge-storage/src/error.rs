use crate::media::MediaRefusal;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("connection failed: {reason}")]
    Connection { reason: String },

    #[error("stored data violates a constraint: {reason}")]
    ConstraintViolated { reason: String },

    #[error("migration '{migration}' failed: {reason}")]
    Migration { migration: String, reason: String },

    #[error("encryption failed")]
    Encryption,

    #[error("decryption failed")]
    Decryption,

    #[error("credentials key file failed: {reason}")]
    CredentialsKeyFile { reason: String },

    #[error("schema version mismatch: expected {expected}, found {found}")]
    SchemaMismatch { expected: u32, found: u32 },

    #[error(
        "database predates the baseline schema (legacy version {found}); open it once with forge {release} first",
        release = crate::LAST_PRE_BASELINE_RELEASE
    )]
    PreBaselineSchema { found: u32 },

    #[error("key not found: {key}")]
    NotFound { key: String },

    #[error("name '{name}' is already in use")]
    NameCollision { name: String },

    #[error("this viewer already has a different voice alias")]
    AliasViewerTaken,

    #[error("global '{name}' has type {actual}, which this operation does not accept")]
    TypeMismatch { name: String, actual: String },

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("validation failed for '{field}': {reason}")]
    ValidationFailed { field: String, reason: String },

    #[error("cannot delete trigger instance: still referenced by {used_in_count} action(s)")]
    ReferenceBlock {
        used_in_count: u32,
        sample_action_names: Vec<String>,
    },

    #[error("the default queue cannot be deleted")]
    DefaultQueueUndeletable,

    #[error(transparent)]
    MediaRefused(#[from] MediaRefusal),

    #[error("cannot delete media: still referenced by {referrer_count} item(s)")]
    MediaReferenced { referrer_count: u32 },

    #[error("'{raw}' is not a media blob id")]
    MalformedMediaBlobId { raw: String },

    #[error("parse error: {0}")]
    Parse(String),

    #[error("stored setting '{key}' cannot be decoded")]
    UndecodableSetting { key: String },

    #[error("setting '{key}' is declared more than once")]
    DuplicateSettingSpec { key: String },

    #[error("setting '{key}' cannot store this value")]
    UnstorableSetting { key: String },

    #[error("'{member}' is not a valid member of the setting family '{family}'")]
    InvalidSettingMember { family: String, member: String },

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl StorageError {
    pub fn stored_secret_unrecoverable(&self) -> bool {
        matches!(self, Self::Decryption)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{MediaFormat, MediaKind};

    mod schema_mismatch_display {
        use super::*;

        fn rendered() -> String {
            StorageError::SchemaMismatch {
                expected: 41,
                found: 17,
            }
            .to_string()
        }

        #[test]
        fn names_expected_version() {
            assert!(rendered().contains("41"));
        }

        #[test]
        fn names_found_version() {
            assert!(rendered().contains("17"));
        }
    }

    mod pre_baseline_schema_display {
        use super::*;

        fn rendered() -> String {
            StorageError::PreBaselineSchema { found: 41 }.to_string()
        }

        #[test]
        fn names_found_version() {
            assert!(rendered().contains("41"));
        }

        #[test]
        fn names_release_to_open_with() {
            assert!(rendered().contains(crate::LAST_PRE_BASELINE_RELEASE));
        }
    }

    mod stored_secret_unrecoverable {
        use super::*;

        fn text() -> String {
            "x".to_owned()
        }

        #[test]
        fn is_true_for_decryption_failure() {
            assert!(StorageError::Decryption.stored_secret_unrecoverable());
        }

        #[test]
        fn is_false_for_other_failure() {
            let others = [
                StorageError::Connection { reason: text() },
                StorageError::ConstraintViolated { reason: text() },
                StorageError::Migration {
                    migration: text(),
                    reason: text(),
                },
                StorageError::Encryption,
                StorageError::CredentialsKeyFile { reason: text() },
                StorageError::SchemaMismatch {
                    expected: 2,
                    found: 1,
                },
                StorageError::PreBaselineSchema { found: 1 },
                StorageError::NotFound { key: text() },
                StorageError::NameCollision { name: text() },
                StorageError::AliasViewerTaken,
                StorageError::TypeMismatch {
                    name: text(),
                    actual: text(),
                },
                StorageError::Serialization(
                    serde_json::from_str::<serde_json::Value>("{").unwrap_err(),
                ),
                StorageError::ValidationFailed {
                    field: text(),
                    reason: text(),
                },
                StorageError::ReferenceBlock {
                    used_in_count: 1,
                    sample_action_names: vec![text()],
                },
                StorageError::DefaultQueueUndeletable,
                StorageError::MediaRefused(MediaRefusal::Unsupported { label: text() }),
                StorageError::MediaRefused(MediaRefusal::TypeMismatch {
                    label: text(),
                    claimed: MediaFormat::Png,
                    detected: MediaFormat::Wav,
                }),
                StorageError::MediaRefused(MediaRefusal::TooLarge {
                    label: text(),
                    size: 2,
                    limit: 1,
                    kind: MediaKind::Image,
                }),
                StorageError::MediaReferenced { referrer_count: 1 },
                StorageError::MalformedMediaBlobId { raw: text() },
                StorageError::Parse(text()),
                StorageError::UndecodableSetting { key: text() },
                StorageError::Io(std::io::Error::other("disk")),
            ];

            let flagged: Vec<String> = others
                .iter()
                .filter(|error| error.stored_secret_unrecoverable())
                .map(|error| format!("{error:?}"))
                .collect();

            assert_eq!(flagged, Vec::<String>::new());
        }
    }
}
