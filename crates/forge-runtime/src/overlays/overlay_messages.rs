use forge_types::{MessageCode, MessageRef, UpstreamDetail};
use std::fmt::Display;

const CORE_NAMESPACE: &str = "core";

pub(crate) const OVERLAY_SERVICE_NOT_RUNNING: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_service_not_running");
pub(crate) const OVERLAY_SHOW_CLEARED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_show_cleared");
pub(crate) const OVERLAY_SHOW_WITHDRAWN: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_show_withdrawn");
pub(crate) const OVERLAY_ROW_WITHHELD: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_row_withheld");
pub(crate) const OVERLAY_SEND_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_send_failed");

fn with_cause(code: MessageCode, cause: impl Display) -> MessageRef {
    MessageRef::new(code).with_detail(UpstreamDetail::from_redacted(cause.to_string()))
}

pub(crate) fn overlay_show_cleared() -> MessageRef {
    MessageRef::new(OVERLAY_SHOW_CLEARED)
}

pub(crate) fn overlay_show_withdrawn() -> MessageRef {
    MessageRef::new(OVERLAY_SHOW_WITHDRAWN)
}

pub(crate) fn overlay_row_withheld() -> MessageRef {
    MessageRef::new(OVERLAY_ROW_WITHHELD)
}

pub(crate) fn overlay_send_failed(cause: impl Display) -> MessageRef {
    with_cause(OVERLAY_SEND_FAILED, cause)
}
