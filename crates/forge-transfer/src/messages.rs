use forge_types::{MessageCatalog, MessageCode, MessageRef, UpstreamDetail, VerbatimText};

use crate::error::TransferError;

const NAMESPACE: &str = "transfer";

const ITEM_ARG: &str = "item";
const OVERLAY_ARG: &str = "overlay";
const ACTION_ARG: &str = "action";
const PATH_ARG: &str = "path";

const EMPTY_PACK: MessageCode = MessageCode::from_static(NAMESPACE, "empty_pack");
const PACK_NAME_REQUIRED: MessageCode = MessageCode::from_static(NAMESPACE, "pack_name_required");
const UNKNOWN_PACK_ITEM: MessageCode = MessageCode::from_static(NAMESPACE, "unknown_pack_item");
const PACK_RESOLUTION_NOT_ALLOWED: MessageCode =
    MessageCode::from_static(NAMESPACE, "pack_resolution_not_allowed");
const PACK_PLAN_STALE: MessageCode = MessageCode::from_static(NAMESPACE, "pack_plan_stale");
const INVALID_OVERLAY_CONFIG: MessageCode =
    MessageCode::from_static(NAMESPACE, "invalid_overlay_config");
const PACK_ACTION_WITHOUT_QUEUE: MessageCode =
    MessageCode::from_static(NAMESPACE, "pack_action_without_queue");
const DATA_CHANGED_DURING_BACKUP: MessageCode =
    MessageCode::from_static(NAMESPACE, "data_changed_during_backup");
const UNSUPPORTED_FILE_NAME: MessageCode =
    MessageCode::from_static(NAMESPACE, "unsupported_file_name");
const ENCRYPTION_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "encryption_failed");
const INTERRUPTED: MessageCode = MessageCode::from_static(NAMESPACE, "interrupted");
const FOREIGN_STAGING: MessageCode = MessageCode::from_static(NAMESPACE, "foreign_staging");
const MALFORMED_RECORD: MessageCode = MessageCode::from_static(NAMESPACE, "malformed_record");
const RESTORE_UNSETTLED: MessageCode = MessageCode::from_static(NAMESPACE, "restore_unsettled");
const RESTORE_BLOCKED: MessageCode = MessageCode::from_static(NAMESPACE, "restore_blocked");
const OPERATION_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "operation_failed");

pub const TRANSFER_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: NAMESPACE,
    codes: &[
        EMPTY_PACK,
        PACK_NAME_REQUIRED,
        UNKNOWN_PACK_ITEM,
        PACK_RESOLUTION_NOT_ALLOWED,
        PACK_PLAN_STALE,
        INVALID_OVERLAY_CONFIG,
        PACK_ACTION_WITHOUT_QUEUE,
        DATA_CHANGED_DURING_BACKUP,
        UNSUPPORTED_FILE_NAME,
        ENCRYPTION_FAILED,
        INTERRUPTED,
        FOREIGN_STAGING,
        MALFORMED_RECORD,
        RESTORE_UNSETTLED,
        RESTORE_BLOCKED,
        OPERATION_FAILED,
    ],
    en_ftl: include_str!("../locales/en/messages.ftl"),
    uk_ftl: include_str!("../locales/uk/messages.ftl"),
};

fn named(code: MessageCode, arg: &'static str, value: &str) -> MessageRef {
    MessageRef::new(code).with_arg(arg, VerbatimText::new(value))
}

fn detailed(code: MessageCode, detail: impl ToString) -> MessageRef {
    MessageRef::new(code).with_detail(UpstreamDetail::from_redacted(detail.to_string()))
}

impl TransferError {
    pub fn user_message(&self) -> MessageRef {
        match self {
            Self::EmptyPack => MessageRef::new(EMPTY_PACK),
            Self::PackNameRequired => MessageRef::new(PACK_NAME_REQUIRED),
            Self::UnknownPackItem { item } => named(UNKNOWN_PACK_ITEM, ITEM_ARG, item),
            Self::PackResolutionNotAllowed { item } => {
                named(PACK_RESOLUTION_NOT_ALLOWED, ITEM_ARG, item)
            }
            Self::PackPlanStale => MessageRef::new(PACK_PLAN_STALE),
            Self::InvalidOverlayConfig { overlay, source } => {
                named(INVALID_OVERLAY_CONFIG, OVERLAY_ARG, overlay)
                    .with_detail(UpstreamDetail::from_redacted(source.to_string()))
            }
            Self::PackActionWithoutQueue { action } => {
                named(PACK_ACTION_WITHOUT_QUEUE, ACTION_ARG, action)
            }
            Self::DataChangedDuringBackup { path } => {
                named(DATA_CHANGED_DURING_BACKUP, PATH_ARG, path)
            }
            Self::UnsupportedFileName { path } => named(UNSUPPORTED_FILE_NAME, PATH_ARG, path),
            Self::Encryption { reason } => detailed(ENCRYPTION_FAILED, reason),
            Self::Interrupted { reason } => detailed(INTERRUPTED, reason),
            Self::ForeignStaging => MessageRef::new(FOREIGN_STAGING),
            Self::MalformedRecord { reason } => detailed(MALFORMED_RECORD, reason),
            Self::RestoreUnsettled => MessageRef::new(RESTORE_UNSETTLED),
            Self::RestoreBlocked { path } => named(RESTORE_BLOCKED, PATH_ARG, path),
            other => detailed(OPERATION_FAILED, other),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use forge_overlay::OverlayError;
    use forge_types::MessageArg;

    use super::*;

    const UPSTREAM: &str = "upstream-cause-text";

    fn invalid_overlay_config() -> TransferError {
        TransferError::InvalidOverlayConfig {
            overlay: "alerts".into(),
            source: OverlayError::UnknownKind(UPSTREAM.into()),
        }
    }

    fn classified_errors() -> Vec<TransferError> {
        vec![
            TransferError::EmptyPack,
            TransferError::PackNameRequired,
            TransferError::UnknownPackItem { item: "a".into() },
            TransferError::PackResolutionNotAllowed { item: "b".into() },
            TransferError::PackPlanStale,
            invalid_overlay_config(),
            TransferError::PackActionWithoutQueue {
                action: "act".into(),
            },
            TransferError::DataChangedDuringBackup { path: "p1".into() },
            TransferError::UnsupportedFileName { path: "p2".into() },
            TransferError::Encryption {
                reason: UPSTREAM.into(),
            },
            TransferError::Interrupted {
                reason: UPSTREAM.into(),
            },
            TransferError::ForeignStaging,
            TransferError::MalformedRecord {
                reason: UPSTREAM.into(),
            },
            TransferError::RestoreUnsettled,
            TransferError::RestoreBlocked { path: "p3".into() },
            TransferError::Io(std::io::Error::other(UPSTREAM)),
        ]
    }

    mod user_message {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::empty_pack(TransferError::EmptyPack, "msg-transfer-empty_pack", None, None)]
        #[case::pack_name_required(
            TransferError::PackNameRequired,
            "msg-transfer-pack_name_required",
            None,
            None
        )]
        #[case::unknown_pack_item(
            TransferError::UnknownPackItem { item: "a".into() },
            "msg-transfer-unknown_pack_item",
            Some(("item", "a")),
            None
        )]
        #[case::pack_resolution_not_allowed(
            TransferError::PackResolutionNotAllowed { item: "b".into() },
            "msg-transfer-pack_resolution_not_allowed",
            Some(("item", "b")),
            None
        )]
        #[case::pack_plan_stale(
            TransferError::PackPlanStale,
            "msg-transfer-pack_plan_stale",
            None,
            None
        )]
        #[case::invalid_overlay_config(
            invalid_overlay_config(),
            "msg-transfer-invalid_overlay_config",
            Some(("overlay", "alerts")),
            Some("unknown overlay type: upstream-cause-text")
        )]
        #[case::pack_action_without_queue(
            TransferError::PackActionWithoutQueue { action: "act".into() },
            "msg-transfer-pack_action_without_queue",
            Some(("action", "act")),
            None
        )]
        #[case::data_changed_during_backup(
            TransferError::DataChangedDuringBackup { path: "p1".into() },
            "msg-transfer-data_changed_during_backup",
            Some(("path", "p1")),
            None
        )]
        #[case::unsupported_file_name(
            TransferError::UnsupportedFileName { path: "p2".into() },
            "msg-transfer-unsupported_file_name",
            Some(("path", "p2")),
            None
        )]
        #[case::encryption(
            TransferError::Encryption { reason: UPSTREAM.into() },
            "msg-transfer-encryption_failed",
            None,
            Some(UPSTREAM)
        )]
        #[case::interrupted(
            TransferError::Interrupted { reason: UPSTREAM.into() },
            "msg-transfer-interrupted",
            None,
            Some(UPSTREAM)
        )]
        #[case::foreign_staging(
            TransferError::ForeignStaging,
            "msg-transfer-foreign_staging",
            None,
            None
        )]
        #[case::malformed_record(
            TransferError::MalformedRecord { reason: UPSTREAM.into() },
            "msg-transfer-malformed_record",
            None,
            Some(UPSTREAM)
        )]
        #[case::restore_unsettled(
            TransferError::RestoreUnsettled,
            "msg-transfer-restore_unsettled",
            None,
            None
        )]
        #[case::restore_blocked(
            TransferError::RestoreBlocked { path: "p3".into() },
            "msg-transfer-restore_blocked",
            Some(("path", "p3")),
            None
        )]
        #[case::io(
            TransferError::Io(std::io::Error::other(UPSTREAM)),
            "msg-transfer-operation_failed",
            None,
            Some("io error: upstream-cause-text")
        )]
        fn maps_error_to_code_argument_and_detail(
            #[case] error: TransferError,
            #[case] key: &str,
            #[case] arg: Option<(&str, &str)>,
            #[case] detail: Option<&str>,
        ) {
            let message = error.user_message();
            let args: Vec<(String, MessageArg)> = message
                .args()
                .map(|(name, value)| (name.to_owned(), value.clone()))
                .collect();
            let expected_args: Vec<(String, MessageArg)> = arg
                .map(|(name, value)| {
                    (
                        name.to_owned(),
                        MessageArg::Verbatim(VerbatimText::new(value)),
                    )
                })
                .into_iter()
                .collect();

            assert_eq!(
                (
                    message.code().ftl_key(),
                    args,
                    message.detail().map(|d| d.as_str().to_owned()),
                ),
                (key.to_owned(), expected_args, detail.map(str::to_owned)),
            );
        }

        #[test]
        fn falls_back_to_operation_failed_with_description_when_unclassified() {
            let error = TransferError::PackRollbackIncomplete {
                cause: Box::new(TransferError::MissingDatabase),
                failure: crate::documents::RollbackFailures::default(),
                snapshot: Some(PathBuf::from("/data/backups/safety.tar.gz")),
            };

            let message = error.user_message();

            assert_eq!(
                (
                    message.code().ftl_key(),
                    message.detail().map(|d| d.as_str().to_owned())
                ),
                (
                    "msg-transfer-operation_failed".to_owned(),
                    Some(error.to_string())
                )
            );
        }
    }

    mod catalog {
        use std::collections::BTreeSet;

        use super::*;

        #[test]
        fn every_catalogued_code_is_produced_by_some_transfer_error() {
            let produced: BTreeSet<String> = classified_errors()
                .iter()
                .map(|error| error.user_message().code().ftl_key())
                .collect();
            let catalogued: BTreeSet<String> = TRANSFER_MESSAGES.ftl_keys().collect();

            assert_eq!(produced, catalogued);
        }
    }
}
