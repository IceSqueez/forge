use forge_types::{MessageCatalog, MessageCode, MessageRef, UpstreamDetail};
use std::fmt::Display;

const CORE_NAMESPACE: &str = "core";

const OVERLAY_SHOW_CLEARED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_show_cleared");
const OVERLAY_SHOW_WITHDRAWN: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_show_withdrawn");
const OVERLAY_ROW_WITHHELD: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_row_withheld");
const OVERLAY_SEND_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "overlay_send_failed");

pub(crate) const OVERLAY_DELIVERY_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: CORE_NAMESPACE,
    codes: &[
        OVERLAY_SHOW_CLEARED,
        OVERLAY_SHOW_WITHDRAWN,
        OVERLAY_ROW_WITHHELD,
        OVERLAY_SEND_FAILED,
    ],
    en_ftl: include_str!("../../locales/en/core/overlays.ftl"),
    uk_ftl: include_str!("../../locales/uk/core/overlays.ftl"),
};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::catalog_parity::assert_localizes_exactly;

    #[test]
    fn the_overlay_delivery_catalog_localizes_exactly_its_constructors_with_their_variables() {
        assert_localizes_exactly(
            &OVERLAY_DELIVERY_MESSAGES,
            &[
                overlay_show_cleared(),
                overlay_show_withdrawn(),
                overlay_row_withheld(),
                overlay_send_failed("c"),
            ],
        );
    }
}
