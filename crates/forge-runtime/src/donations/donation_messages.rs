use forge_types::{MessageCode, MessageRef};

const CORE_NAMESPACE: &str = "core";

pub(crate) const TEST_DONATION_NOT_ANNOUNCED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "test_donation_not_announced");
pub(crate) const CURRENCY_INVALID: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "currency_invalid");
pub(crate) const AMOUNT_INVALID: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "amount_invalid");

pub(crate) fn currency_invalid() -> MessageRef {
    MessageRef::new(CURRENCY_INVALID)
}

pub(crate) fn amount_invalid() -> MessageRef {
    MessageRef::new(AMOUNT_INVALID)
}

pub(crate) fn test_donation_not_announced() -> MessageRef {
    MessageRef::new(TEST_DONATION_NOT_ANNOUNCED)
}
