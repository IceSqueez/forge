use forge_overlay::OverlayError;
use forge_overlay_delivery::OverlayDeliveryError;
use forge_types::{MessageCatalog, MessageCode, MessageRef, VerbatimText};

use crate::shared::repo_failure::{ITEM_GONE, OPERATION_FAILED, RepoFailure, VALUE_REJECTED};

const NAMESPACE: &str = "overlay_designer";

const KIND_ARG: &str = "kind";
const CAPACITY_ARG: &str = "capacity";

const KIND_UNAVAILABLE: MessageCode = MessageCode::from_static(NAMESPACE, "kind_unavailable");
const QUEUE_FULL: MessageCode = MessageCode::from_static(NAMESPACE, "queue_full");
const SLOT_BOUND: MessageCode = MessageCode::from_static(NAMESPACE, "slot_bound");

pub(crate) const OVERLAY_DESIGNER_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: NAMESPACE,
    codes: &[KIND_UNAVAILABLE, QUEUE_FULL, SLOT_BOUND],
    en_ftl: include_str!("../../../locales/en/overlay_designer_messages.ftl"),
    uk_ftl: include_str!("../../../locales/uk/overlay_designer_messages.ftl"),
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
