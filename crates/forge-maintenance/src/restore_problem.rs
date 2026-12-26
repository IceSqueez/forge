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
