use std::io::ErrorKind;

use time::OffsetDateTime;

use crate::error::TransferError;
use crate::scheduled::usage::StorageUsed;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureCategory {
    DestinationMissing,
    DestinationNotWritable,
    DiskFull,
    DestinationInsideBackupScope,
    KeyMissing,
    KeyUnreadable,
    KeyOutdated,
    SnapshotFailed,
    StateNotSaved,
    Interrupted,
}

impl FailureCategory {
    pub(crate) fn of(error: &TransferError) -> Self {
        match error {
            TransferError::Io(io) => match io.kind() {
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::DiskFull,
                ErrorKind::NotFound => Self::DestinationMissing,
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
                    Self::DestinationNotWritable
                }
                _ => Self::SnapshotFailed,
            },
            TransferError::ScheduleKeyUnreadable { .. } => Self::KeyUnreadable,
            TransferError::ScheduleKeyOutdated => Self::KeyOutdated,
            TransferError::Interrupted { .. } => Self::Interrupted,
            _ => Self::SnapshotFailed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureStreak {
    pub category: FailureCategory,
    pub since: OffsetDateTime,
    pub attempts: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleState {
    Disabled,
    Idle,
    Running,
    Suspended,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledBackupStatus {
    pub state: ScheduleState,
    pub last_success_at: Option<OffsetDateTime>,
    pub failure: Option<FailureStreak>,
    pub next_due: Option<OffsetDateTime>,
    pub prune_failures: u32,
    pub storage_used: Option<StorageUsed>,
}

impl ScheduledBackupStatus {
    pub(crate) fn initial() -> Self {
        Self {
            state: ScheduleState::Disabled,
            last_success_at: None,
            failure: None,
            next_due: None,
            prune_failures: 0,
            storage_used: None,
        }
    }
}

#[cfg(test)]
mod tests {
    mod failure_category {
        use rstest::rstest;

        use super::super::*;

        fn io(kind: ErrorKind) -> TransferError {
            TransferError::Io(std::io::Error::from(kind))
        }

        #[rstest]
        #[case::storage_full(io(ErrorKind::StorageFull), FailureCategory::DiskFull)]
        #[case::quota_exceeded(io(ErrorKind::QuotaExceeded), FailureCategory::DiskFull)]
        #[case::not_found(io(ErrorKind::NotFound), FailureCategory::DestinationMissing)]
        #[case::permission_denied(
            io(ErrorKind::PermissionDenied),
            FailureCategory::DestinationNotWritable
        )]
        #[case::read_only_fs(
            io(ErrorKind::ReadOnlyFilesystem),
            FailureCategory::DestinationNotWritable
        )]
        #[case::broken_pipe(io(ErrorKind::BrokenPipe), FailureCategory::SnapshotFailed)]
        #[case::key_unreadable(
            TransferError::ScheduleKeyUnreadable { reason: "bad".into() },
            FailureCategory::KeyUnreadable
        )]
        #[case::interrupted(
            TransferError::Interrupted { reason: "stop".into() },
            FailureCategory::Interrupted
        )]
        #[case::worker_failed(
            TransferError::WorkerFailed { reason: "panic".into() },
            FailureCategory::SnapshotFailed
        )]
        #[case::encryption(
            TransferError::Encryption { reason: "x".into() },
            FailureCategory::SnapshotFailed
        )]
        fn maps_error_to_actionable_category(
            #[case] error: TransferError,
            #[case] expected: FailureCategory,
        ) {
            assert_eq!(FailureCategory::of(&error), expected);
        }
    }
}
