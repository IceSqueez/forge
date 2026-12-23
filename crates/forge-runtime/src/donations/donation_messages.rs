use forge_types::{MessageCatalog, MessageCode, MessageRef};

const CORE_NAMESPACE: &str = "core";

const TEST_DONATION_NOT_ANNOUNCED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "test_donation_not_announced");
const CURRENCY_INVALID: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "currency_invalid");
const AMOUNT_INVALID: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "amount_invalid");

pub(crate) const DONATION_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: CORE_NAMESPACE,
    codes: &[
        TEST_DONATION_NOT_ANNOUNCED,
        CURRENCY_INVALID,
        AMOUNT_INVALID,
    ],
    en_ftl: include_str!("../../locales/en/core/donations.ftl"),
    uk_ftl: include_str!("../../locales/uk/core/donations.ftl"),
};

pub(crate) fn currency_invalid() -> MessageRef {
    MessageRef::new(CURRENCY_INVALID)
}

pub(crate) fn amount_invalid() -> MessageRef {
    MessageRef::new(AMOUNT_INVALID)
}

pub(crate) fn test_donation_not_announced() -> MessageRef {
    MessageRef::new(TEST_DONATION_NOT_ANNOUNCED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::catalog_parity::assert_localizes_exactly;

    #[test]
    fn the_donation_catalog_localizes_exactly_its_constructors_with_their_variables() {
        assert_localizes_exactly(
            &DONATION_MESSAGES,
            &[
                test_donation_not_announced(),
                currency_invalid(),
                amount_invalid(),
            ],
        );
    }
}
