use forge_components::tr;
use forge_transfer::{BundleKind, TransferError};

use forge_ui_base::FailureWording;
use forge_ui_base::resolve_message;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RestoreProblem {
    NotABundle,
    UnknownKind,
    KindMismatch {
        expected: BundleKind,
        found: BundleKind,
    },
    NewerDocuments {
        found: u32,
        supported: u32,
    },
    RetiredDocuments {
        found: u32,
        supported: u32,
    },
    NewerFormat {
        found: u32,
        supported: u32,
    },
    NewerSchema {
        found: u32,
        supported: u32,
    },
    SchemaTooOld {
        found: u32,
        release: &'static str,
    },
    UnrecognizedDatabase,
    UnknownEncryption,
    PassphraseRequired,
    PassphraseTooShort {
        minimum: usize,
    },
    WrongPassphrase,
    Damaged,
    MissingCredentialsKey,
    UpdateInProgress,
    RestoreAlreadyPending,
    Unavailable,
    Failed(String),
}

impl RestoreProblem {
    pub(crate) fn of(error: &TransferError) -> Self {
        Self::classified(error)
            .unwrap_or_else(|| Self::Failed(resolve_message(&error.user_message()).inline()))
    }

    pub(crate) fn classified(error: &TransferError) -> Option<Self> {
        Some(match error {
            TransferError::NotABundle => Self::NotABundle,
            TransferError::UnknownKind { .. } => Self::UnknownKind,
            TransferError::KindMismatch { expected, found } => Self::KindMismatch {
                expected: *expected,
                found: *found,
            },
            TransferError::NewerPackDocuments { found, supported }
            | TransferError::NewerSetupDocuments { found, supported } => Self::NewerDocuments {
                found: *found,
                supported: *supported,
            },
            TransferError::RetiredDocuments { found, supported } => Self::RetiredDocuments {
                found: *found,
                supported: *supported,
            },
            TransferError::NewerFormat { found, supported } => Self::NewerFormat {
                found: *found,
                supported: *supported,
            },
            TransferError::NewerSchema { found, supported } => Self::NewerSchema {
                found: *found,
                supported: *supported,
            },
            TransferError::SchemaNotAdoptable { found, release } => Self::SchemaTooOld {
                found: *found,
                release,
            },
            TransferError::UnrecognizedDatabase => Self::UnrecognizedDatabase,
            TransferError::UnknownEncryption { .. } => Self::UnknownEncryption,
            TransferError::PassphraseRequired => Self::PassphraseRequired,
            TransferError::PassphraseTooShort { minimum } => {
                Self::PassphraseTooShort { minimum: *minimum }
            }
            TransferError::WrongPassphrase => Self::WrongPassphrase,
            TransferError::Damaged { .. }
            | TransferError::UnsafeEntry { .. }
            | TransferError::EntryTooLarge { .. }
            | TransferError::ArchiveTooLarge { .. }
            | TransferError::TooManyEntries { .. }
            | TransferError::DigestMismatch { .. }
            | TransferError::ContentsMismatch { .. }
            | TransferError::MissingDatabase
            | TransferError::ExcessiveWorkFactor { .. } => Self::Damaged,
            TransferError::MissingCredentialsKey => Self::MissingCredentialsKey,
            TransferError::UpdateInProgress => Self::UpdateInProgress,
            TransferError::RestoreAlreadyPending => Self::RestoreAlreadyPending,
            _ => return None,
        })
    }

    pub(crate) fn plain_text(&self) -> String {
        match self {
            Self::Failed(text) => text.clone(),
            other => other.message(),
        }
    }

    pub(crate) fn message(&self) -> String {
        match self {
            Self::NotABundle => tr!("restore_problem_not_a_bundle"),
            Self::UnknownKind => tr!("restore_problem_unknown_kind"),
            Self::KindMismatch { expected, found } => tr!(
                "restore_problem_kind_mismatch",
                found = kind_name(*found),
                expected = kind_name(*expected)
            ),
            Self::NewerDocuments { found, supported } => tr!(
                "restore_problem_newer_documents",
                found = found.to_string(),
                supported = supported.to_string()
            ),
            Self::RetiredDocuments { found, supported } => tr!(
                "restore_problem_retired_documents",
                found = found.to_string(),
                supported = supported.to_string()
            ),
            Self::NewerFormat { found, supported } => tr!(
                "restore_problem_newer_format",
                found = found.to_string(),
                supported = supported.to_string()
            ),
            Self::NewerSchema { found, supported } => tr!(
                "restore_problem_newer_schema",
                found = found.to_string(),
                supported = supported.to_string()
            ),
            Self::SchemaTooOld { found, release } => tr!(
                "restore_problem_schema_too_old",
                found = found.to_string(),
                release = *release
            ),
            Self::UnrecognizedDatabase => tr!("restore_problem_unrecognized_database"),
            Self::UnknownEncryption => tr!("restore_problem_unknown_encryption"),
            Self::PassphraseRequired => tr!("restore_problem_passphrase_required"),
            Self::PassphraseTooShort { minimum } => tr!(
                "restore_problem_passphrase_too_short",
                min = minimum.to_string()
            ),
            Self::WrongPassphrase => tr!("restore_problem_wrong_passphrase"),
            Self::Damaged => tr!("restore_problem_damaged"),
            Self::MissingCredentialsKey => tr!("restore_problem_missing_key"),
            Self::UpdateInProgress => tr!("restore_problem_update_in_progress"),
            Self::RestoreAlreadyPending => tr!("restore_problem_already_pending"),
            Self::Unavailable => tr!("restore_problem_unavailable"),
            Self::Failed(error) => tr!("restore_problem_failed", error = error.as_str()),
        }
    }
}

impl FailureWording for RestoreProblem {
    fn text(&self) -> String {
        self.message()
    }
}

fn kind_name(kind: BundleKind) -> String {
    match kind {
        BundleKind::Full => tr!("bundle_kind_full"),
        BundleKind::Pack => tr!("bundle_kind_pack"),
        BundleKind::Setup => tr!("bundle_kind_setup"),
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::Language;
    use forge_transfer::{BundleKind, TransferError};
    use rstest::rstest;

    use super::RestoreProblem;
    use crate::test_support::install_language;

    mod of {
        use super::*;

        #[test]
        fn reports_integrity_failure_as_damaged() {
            let errors = [
                TransferError::Damaged {
                    reason: "truncated".to_owned(),
                },
                TransferError::UnsafeEntry {
                    path: "../escape".to_owned(),
                    reason: "parent component",
                },
                TransferError::EntryTooLarge {
                    path: "forge/forge.db".to_owned(),
                    size: 2,
                    limit: 1,
                },
                TransferError::ArchiveTooLarge { limit: 1 },
                TransferError::TooManyEntries { limit: 1 },
                TransferError::DigestMismatch {
                    path: "forge/forge.db".to_owned(),
                },
                TransferError::ContentsMismatch {
                    path: "forge/media".to_owned(),
                },
                TransferError::MissingDatabase,
                TransferError::ExcessiveWorkFactor {
                    required: 30,
                    cap: 20,
                },
            ];

            for error in errors {
                assert_eq!(
                    RestoreProblem::of(&error),
                    RestoreProblem::Damaged,
                    "{error:?}"
                );
            }
        }

        #[rstest]
        #[case::wrong_passphrase(TransferError::WrongPassphrase, RestoreProblem::WrongPassphrase)]
        #[case::not_a_bundle(TransferError::NotABundle, RestoreProblem::NotABundle)]
        #[case::unknown_kind(
            TransferError::UnknownKind { kind: "theme".to_owned() },
            RestoreProblem::UnknownKind
        )]
        #[case::unrecognized_database(
            TransferError::UnrecognizedDatabase,
            RestoreProblem::UnrecognizedDatabase
        )]
        #[case::unknown_encryption(
            TransferError::UnknownEncryption { scheme: "rot13".to_owned(), version: 9 },
            RestoreProblem::UnknownEncryption
        )]
        #[case::passphrase_required(
            TransferError::PassphraseRequired,
            RestoreProblem::PassphraseRequired
        )]
        #[case::passphrase_too_short(
            TransferError::PassphraseTooShort { minimum: 12 },
            RestoreProblem::PassphraseTooShort { minimum: 12 }
        )]
        #[case::missing_credentials_key(
            TransferError::MissingCredentialsKey,
            RestoreProblem::MissingCredentialsKey
        )]
        #[case::update_in_progress(
            TransferError::UpdateInProgress,
            RestoreProblem::UpdateInProgress
        )]
        #[case::restore_already_pending(
            TransferError::RestoreAlreadyPending,
            RestoreProblem::RestoreAlreadyPending
        )]
        #[case::kind_mismatch(
            TransferError::KindMismatch { expected: BundleKind::Pack, found: BundleKind::Full },
            RestoreProblem::KindMismatch { expected: BundleKind::Pack, found: BundleKind::Full }
        )]
        #[case::newer_pack_documents(
            TransferError::NewerPackDocuments { found: 4, supported: 2 },
            RestoreProblem::NewerDocuments { found: 4, supported: 2 }
        )]
        #[case::newer_setup_documents(
            TransferError::NewerSetupDocuments { found: 6, supported: 5 },
            RestoreProblem::NewerDocuments { found: 6, supported: 5 }
        )]
        #[case::retired_documents(
            TransferError::RetiredDocuments { found: 1, supported: 2 },
            RestoreProblem::RetiredDocuments { found: 1, supported: 2 }
        )]
        fn keeps_actionable_class(#[case] error: TransferError, #[case] expected: RestoreProblem) {
            assert_eq!(RestoreProblem::of(&error), expected);
        }

        #[test]
        fn keeps_unclassified_error_text_with_offending_path() {
            install_language(Language::En);
            let error = TransferError::RestoreBlocked {
                path: "media-in-the-way".to_owned(),
            };

            let problem = RestoreProblem::of(&error);

            let RestoreProblem::Failed(text) = &problem else {
                panic!("expected Failed, got {problem:?}");
            };
            assert_eq!(
                text.replace(crate::test_support::FORMAT_ISOLATES, ""),
                "\"media-in-the-way\" is in the way of the restore"
            );
        }
    }

    mod message {
        use super::*;

        #[test]
        fn wrong_passphrase_differs_from_damaged() {
            install_language(Language::En);

            assert_ne!(
                RestoreProblem::WrongPassphrase.message(),
                RestoreProblem::Damaged.message()
            );
        }

        #[rstest]
        #[case::newer_format(TransferError::NewerFormat { found: 7, supported: 3 }, ["7", "3"])]
        #[case::newer_schema(TransferError::NewerSchema { found: 91, supported: 58 }, ["91", "58"])]
        #[case::newer_pack_documents(
            TransferError::NewerPackDocuments { found: 4, supported: 2 },
            ["4", "2"]
        )]
        #[case::schema_not_adoptable(
            TransferError::SchemaNotAdoptable { found: 12, release: "0.4.2" },
            ["12", "0.4.2"]
        )]
        fn names_both_versions(#[case] error: TransferError, #[case] wanted: [&str; 2]) {
            install_language(Language::En);

            let message = RestoreProblem::of(&error).message();

            assert!(
                wanted.iter().all(|part| message.contains(part)),
                "{message:?}"
            );
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn names_minimum_passphrase_length(#[case] language: Language) {
            install_language(language);

            let message =
                RestoreProblem::of(&TransferError::PassphraseTooShort { minimum: 12 }).message();

            assert!(message.contains("12"), "{message:?}");
        }

        #[test]
        fn kind_mismatch_names_found_before_expected() {
            install_language(Language::En);
            let error = TransferError::KindMismatch {
                expected: BundleKind::Full,
                found: BundleKind::Setup,
            };

            let message = RestoreProblem::of(&error)
                .message()
                .replace(crate::test_support::FORMAT_ISOLATES, "");

            assert!(
                message.contains("a forge setup, not a full backup"),
                "{message:?}"
            );
        }
    }

    mod plain_text {
        use super::*;

        #[test]
        fn stored_text_for_failure() {
            let failed = RestoreProblem::Failed("disk on fire".to_owned());

            assert_eq!(failed.plain_text(), "disk on fire");
        }

        #[test]
        fn message_for_classified_problem() {
            install_language(Language::En);
            let classified = RestoreProblem::NotABundle;

            assert_eq!(classified.plain_text(), classified.message());
        }
    }
}
