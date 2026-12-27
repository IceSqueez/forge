use std::path::{Path, PathBuf};

use forge_overlay::OverlayError;
use forge_storage::StorageError;

use crate::bundle::manifest::BundleKind;
use crate::documents::RollbackFailures;

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("this file is not a forge bundle or backup")]
    NotABundle,

    #[error("this file holds an unknown kind of forge data ('{kind}')")]
    UnknownKind { kind: String },

    #[error("this file is a forge {found}, not a {expected}")]
    KindMismatch {
        expected: BundleKind,
        found: BundleKind,
    },

    #[error("this pack uses document format {found}; this forge reads up to format {supported}")]
    NewerPackDocuments { found: u32, supported: u32 },

    #[error("this file uses retired document format {found}; this forge reads format {supported}")]
    RetiredDocuments { found: u32, supported: u32 },

    #[error("the pack has no actions to export")]
    EmptyPack,

    #[error("the pack needs a name")]
    PackNameRequired,

    #[error("the pack has no item {item}")]
    UnknownPackItem { item: String },

    #[error("{item} has no conflict, so it is always imported")]
    PackResolutionNotAllowed { item: String },

    #[error("forge data changed since the pack preview was built; review the preview again")]
    PackPlanStale,

    #[error("overlay '{overlay}' has settings this forge does not accept: {source}")]
    InvalidOverlayConfig {
        overlay: String,
        source: OverlayError,
    },

    #[error("action '{action}' needs a queue that neither the pack nor this forge has")]
    PackActionWithoutQueue { action: String },

    #[error(
        "the pack import failed ({cause}) and could not be fully undone ({failure}){}",
        safety_backup_hint(.snapshot.as_deref())
    )]
    PackRollbackIncomplete {
        cause: Box<TransferError>,
        failure: RollbackFailures,
        snapshot: Option<PathBuf>,
    },

    #[error("this setup uses document format {found}; this forge reads up to format {supported}")]
    NewerSetupDocuments { found: u32, supported: u32 },

    #[error(
        "the setup import failed ({cause}) and could not be fully undone ({failure}); restore the safety backup at {}",
        .snapshot.display()
    )]
    SetupRollbackIncomplete {
        cause: Box<TransferError>,
        failure: RollbackFailures,
        snapshot: PathBuf,
    },

    #[error("this file uses bundle format {found}; this forge reads up to format {supported}")]
    NewerFormat { found: u32, supported: u32 },

    #[error("this file holds schema {found}; this forge supports up to schema {supported}")]
    NewerSchema { found: u32, supported: u32 },

    #[error(
        "this backup's database (legacy schema {found}) is too old to restore; open it once with forge {release} first"
    )]
    SchemaNotAdoptable { found: u32, release: &'static str },

    #[error("this backup's database is not one forge can open")]
    UnrecognizedDatabase,

    #[error("this file is encrypted with an unknown scheme ('{scheme}' version {version})")]
    UnknownEncryption { scheme: String, version: u32 },

    #[error("this backup is encrypted; a passphrase is required")]
    PassphraseRequired,

    #[error("the passphrase must be at least {minimum} characters")]
    PassphraseTooShort { minimum: usize },

    #[error("wrong passphrase")]
    WrongPassphrase,

    #[error("this backup demands scrypt work factor {required}; forge accepts at most {cap}")]
    ExcessiveWorkFactor { required: u8, cap: u8 },

    #[error("the file is damaged: {reason}")]
    Damaged { reason: String },

    #[error("archive entry '{path}' is not allowed: {reason}")]
    UnsafeEntry { path: String, reason: &'static str },

    #[error("archive entry '{path}' is {size} bytes, over the {limit} byte limit")]
    EntryTooLarge { path: String, size: u64, limit: u64 },

    #[error("the archive unpacks to more than {limit} bytes")]
    ArchiveTooLarge { limit: u64 },

    #[error("the archive has more than {limit} entries")]
    TooManyEntries { limit: usize },

    #[error("archive entry '{path}' does not match its recorded digest or size")]
    DigestMismatch { path: String },

    #[error("archive entry '{path}' is missing from the archive or its manifest")]
    ContentsMismatch { path: String },

    #[error("the backup has no database")]
    MissingDatabase,

    #[error("the backup holds logins but not the key that decrypts them")]
    MissingCredentialsKey,

    #[error("'{path}' changed while the backup was being written; try again")]
    DataChangedDuringBackup { path: String },

    #[error("'{path}' has a name that cannot be stored in a backup")]
    UnsupportedFileName { path: String },

    #[error("encryption failed: {reason}")]
    Encryption { reason: String },

    #[error("the operation was interrupted: {reason}")]
    Interrupted { reason: String },

    #[error("a background task failed: {reason}")]
    WorkerFailed { reason: String },

    #[error("the stored backup key cannot be read: {reason}")]
    ScheduleKeyUnreadable { reason: String },

    #[error(
        "the stored backup key uses a retired key type; change the schedule passphrase to renew it"
    )]
    ScheduleKeyOutdated,

    #[error("an update is ready or being installed; finish or dismiss it before restoring")]
    UpdateInProgress,

    #[error("a restore is already pending")]
    RestoreAlreadyPending,

    #[error("the staged restore is not inside this data folder")]
    ForeignStaging,

    #[error("a restore bookkeeping file is unreadable: {reason}")]
    MalformedRecord { reason: String },

    #[error("an interrupted restore can only be finished while holding the single-instance lock")]
    RestoreUnsettled,

    #[error("'{path}' is in the way of the restore")]
    RestoreBlocked { path: String },

    #[error(transparent)]
    Storage(#[from] StorageError),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

fn safety_backup_hint(snapshot: Option<&Path>) -> String {
    snapshot.map_or_else(String::new, |path| {
        format!("; restore the safety backup at {}", path.display())
    })
}

impl TransferError {
    pub(crate) fn damaged(reason: impl std::fmt::Display) -> Self {
        Self::Damaged {
            reason: reason.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    mod incomplete_rollback {
        use std::path::PathBuf;

        use rstest::rstest;

        use super::super::{RollbackFailures, TransferError};

        const SNAPSHOT: &str = "/data/backups/forge-pre-setup-20261019-a1b2c3.tar.gz";

        fn cause() -> Box<TransferError> {
            Box::new(TransferError::MissingDatabase)
        }

        #[rstest]
        #[case::pack(TransferError::PackRollbackIncomplete {
            cause: cause(),
            failure: RollbackFailures::default(),
            snapshot: Some(PathBuf::from(SNAPSHOT)),
        })]
        #[case::setup(TransferError::SetupRollbackIncomplete {
            cause: cause(),
            failure: RollbackFailures::default(),
            snapshot: PathBuf::from(SNAPSHOT),
        })]
        fn display_names_safety_backup_when_snapshot_taken(#[case] error: TransferError) {
            assert!(error.to_string().contains(SNAPSHOT), "{error}");
        }

        #[test]
        fn display_omits_safety_backup_when_pack_has_no_snapshot() {
            let error = TransferError::PackRollbackIncomplete {
                cause: cause(),
                failure: RollbackFailures::default(),
                snapshot: None,
            };

            assert!(!error.to_string().contains("safety backup"), "{error}");
        }
    }
}
