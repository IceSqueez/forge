use forge_overlay::OverlayError;
use forge_overlay_delivery::OverlayDeliveryError;
use forge_types::{MessageCatalog, MessageCode, MessageRef, VerbatimText};

use forge_ui_base::{ITEM_GONE, OPERATION_FAILED, RepoFailure, VALUE_REJECTED};

const NAMESPACE: &str = "overlay_designer";

const KIND_ARG: &str = "kind";
const CAPACITY_ARG: &str = "capacity";

const KIND_UNAVAILABLE: MessageCode = MessageCode::from_static(NAMESPACE, "kind_unavailable");
const QUEUE_FULL: MessageCode = MessageCode::from_static(NAMESPACE, "queue_full");
const SLOT_BOUND: MessageCode = MessageCode::from_static(NAMESPACE, "slot_bound");

pub const OVERLAY_DESIGNER_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: NAMESPACE,
    codes: &[KIND_UNAVAILABLE, QUEUE_FULL, SLOT_BOUND],
    en_ftl: include_str!("../../locales/en/overlay_designer_messages.ftl"),
    uk_ftl: include_str!("../../locales/uk/overlay_designer_messages.ftl"),
};

pub(crate) fn delivery_failure(error: OverlayDeliveryError) -> RepoFailure {
    let message = match &error {
        OverlayDeliveryError::Storage(storage) => return RepoFailure::from_storage_ref(storage),
        OverlayDeliveryError::Overlay(overlay) => return overlay_failure(overlay),
        OverlayDeliveryError::UnknownOverlay(_) | OverlayDeliveryError::UnknownLatestSlot(_) => {
            MessageRef::new(ITEM_GONE)
        }
        OverlayDeliveryError::UnavailableOverlayKind { kind_id, .. } => {
            MessageRef::new(KIND_UNAVAILABLE)
                .with_arg(KIND_ARG, VerbatimText::new(kind_id.as_str()))
        }
        OverlayDeliveryError::ShowQueueFull { capacity, .. } => MessageRef::new(QUEUE_FULL)
            .with_arg(CAPACITY_ARG, i64::try_from(*capacity).unwrap_or(i64::MAX)),
        OverlayDeliveryError::SlotBound(_) => MessageRef::new(SLOT_BOUND),
        OverlayDeliveryError::FileWorkInterrupted => MessageRef::new(OPERATION_FAILED),
    };
    RepoFailure::shown(message, error)
}

pub(crate) fn overlay_failure(error: &OverlayError) -> RepoFailure {
    RepoFailure::shown(MessageRef::new(VALUE_REJECTED), error)
}

#[cfg(test)]
mod tests {
    use forge_overlay::OverlayError;
    use forge_overlay_delivery::OverlayDeliveryError;
    use forge_storage::{Language, OverlayId, StorageError};
    use rstest::rstest;

    use super::{delivery_failure, overlay_failure};
    use crate::test_support::{FORMAT_ISOLATES, install_language};

    const OPERATION: &str = "The operation failed. Details are in the log.";
    const GONE: &str = "This item no longer exists. Reload the screen and try again.";
    const REJECTED: &str = "This value was not accepted. Check it and try again.";
    const STORAGE_FAILED: &str = "forge could not read or write its data. Details are in the log.";

    fn overlay_id() -> OverlayId {
        OverlayId::new("overlay-1")
    }

    #[rstest]
    #[case::storage(
        OverlayDeliveryError::Storage(StorageError::Connection { reason: "database is locked".to_owned() }),
        STORAGE_FAILED
    )]
    #[case::unknown_latest_slot(OverlayDeliveryError::UnknownLatestSlot("follower".to_owned()), GONE)]
    #[case::unknown_overlay(OverlayDeliveryError::UnknownOverlay(overlay_id()), GONE)]
    #[case::unavailable_kind(
        OverlayDeliveryError::UnavailableOverlayKind { id: overlay_id(), kind_id: "alert".to_owned() },
        "This overlay needs the type alert, which this version of forge does not have."
    )]
    #[case::overlay(
        OverlayDeliveryError::Overlay(OverlayError::UnknownKind("alert".to_owned())),
        REJECTED
    )]
    #[case::file_work_interrupted(OverlayDeliveryError::FileWorkInterrupted, OPERATION)]
    #[case::show_queue_full(
        OverlayDeliveryError::ShowQueueFull { id: overlay_id(), capacity: 8 },
        "This overlay already has 8 shows waiting, so this one was not queued."
    )]
    #[case::slot_bound(
        OverlayDeliveryError::SlotBound(overlay_id()),
        "This overlay shows a latest value and takes no content from actions."
    )]
    fn shows_fixed_message_for_each_delivery_error(
        #[case] error: OverlayDeliveryError,
        #[case] expected: &str,
    ) {
        install_language(Language::En);

        let shown = delivery_failure(error).text().replace(FORMAT_ISOLATES, "");

        assert_eq!(shown, expected);
    }

    #[test]
    fn overlay_error_keeps_cause_for_log() {
        install_language(Language::En);
        let error = OverlayError::OutOfRange {
            key: "size".to_owned(),
            min: 1,
            max: 9,
        };

        let failure = overlay_failure(&error);

        assert_eq!(failure.to_string(), error.to_string());
    }
}
