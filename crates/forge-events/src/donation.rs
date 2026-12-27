use std::fmt;

use forge_types::{
    CurrencyCode, Donation, DonorVisibility, IntegrationId, MoneyAmount, RedactedText,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::TypedEvent;

pub const DONATION_RECEIVED_KIND: &str = "donation.received";
pub const DONATION_PROVIDER_CONFIG_KEY: &str = "provider";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct DonationReceived {
    pub provider: IntegrationId,
    pub donation_id: String,
    pub donor_name: String,
    pub donor_visibility: DonorVisibility,
    pub message: Option<String>,
    pub amount_micros: u64,
    pub currency: CurrencyCode,
    #[serde(with = "time::serde::rfc3339")]
    pub occurred_at: OffsetDateTime,
    #[serde(rename = "test")]
    pub is_test: bool,
}

impl DonationReceived {
    pub fn announce(donation: &Donation, anonymous_name: &str) -> Option<Self> {
        if !donation.origin.announces() {
            return None;
        }
        Some(Self {
            provider: donation.provider.clone(),
            donation_id: donation.donation_id.clone(),
            donor_name: donation
                .donor
                .shown_name()
                .unwrap_or(anonymous_name)
                .to_owned(),
            donor_visibility: donation.donor.visibility(),
            message: donation.message.clone(),
            amount_micros: donation.amount.micros(),
            currency: donation.amount.currency().clone(),
            occurred_at: donation.occurred_at,
            is_test: donation.origin.is_test(),
        })
    }

    pub fn amount(&self) -> MoneyAmount {
        MoneyAmount::from_micros(self.amount_micros, self.currency.clone())
    }
}

impl TypedEvent for DonationReceived {
    const KIND: &'static str = DONATION_RECEIVED_KIND;
}

impl fmt::Debug for DonationReceived {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DonationReceived")
            .field("provider", &self.provider)
            .field("donation_id", &self.donation_id)
            .field("donor_name", &RedactedText::new(&self.donor_name))
            .field("donor_visibility", &self.donor_visibility)
            .field("message", &self.message.as_deref().map(RedactedText::new))
            .field("amount_micros", &self.amount_micros)
            .field("currency", &self.currency)
            .field("occurred_at", &self.occurred_at)
            .field("is_test", &self.is_test)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{DonationOrigin, Donor};
    use rstest::rstest;

    use super::*;
    use crate::{Event, EventSource};

    const PLACEHOLDER: &str = "Anonymous donor";
    const DONOR_NAME: &str = "SecretDonorName";
    const MESSAGE: &str = "private message body";

    fn donation(donor: Donor, origin: DonationOrigin) -> Donation {
        Donation {
            provider: IntegrationId::from_static("donatello"),
            donation_id: "d-1".to_owned(),
            donor,
            message: Some(MESSAGE.to_owned()),
            amount: MoneyAmount::from_micros(12_500_000, CurrencyCode::parse("UAH").unwrap()),
            occurred_at: OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap(),
            origin,
        }
    }

    mod announce {
        use super::*;

        #[test]
        fn skips_history_donation() {
            let announced = DonationReceived::announce(
                &donation(Donor::Named(DONOR_NAME.to_owned()), DonationOrigin::History),
                PLACEHOLDER,
            );

            assert_eq!(announced, None);
        }

        #[rstest]
        #[case::live_origin(DonationOrigin::Live, false)]
        #[case::test_origin(DonationOrigin::Test, true)]
        fn flags_only_test_donation_as_test(#[case] origin: DonationOrigin, #[case] is_test: bool) {
            let announced = DonationReceived::announce(
                &donation(Donor::Named(DONOR_NAME.to_owned()), origin),
                PLACEHOLDER,
            )
            .unwrap();

            assert_eq!(announced.is_test, is_test);
        }

        #[rstest]
        #[case::named(Donor::Named(DONOR_NAME.to_owned()), DONOR_NAME, DonorVisibility::Named)]
        #[case::anonymous(Donor::Anonymous, PLACEHOLDER, DonorVisibility::Anonymous)]
        #[case::hidden(Donor::Hidden, PLACEHOLDER, DonorVisibility::Hidden)]
        fn shows_placeholder_unless_donor_is_named(
            #[case] donor: Donor,
            #[case] shown: &str,
            #[case] visibility: DonorVisibility,
        ) {
            let announced =
                DonationReceived::announce(&donation(donor, DonationOrigin::Live), PLACEHOLDER)
                    .unwrap();

            assert_eq!(
                (announced.donor_name.as_str(), announced.donor_visibility),
                (shown, visibility)
            );
        }

        #[test]
        fn preserves_amount_provider_id_message_and_time() {
            let source = donation(Donor::Anonymous, DonationOrigin::Live);

            let announced = DonationReceived::announce(&source, PLACEHOLDER).unwrap();

            assert_eq!(
                (
                    announced.amount(),
                    announced.provider.clone(),
                    announced.donation_id.clone(),
                    announced.message.clone(),
                    announced.occurred_at,
                ),
                (
                    source.amount.clone(),
                    source.provider.clone(),
                    source.donation_id.clone(),
                    source.message.clone(),
                    source.occurred_at,
                )
            );
        }
    }

    mod from_event {
        use super::*;

        fn valid_payload() -> serde_json::Value {
            DonationReceived::announce(
                &donation(Donor::Anonymous, DonationOrigin::Live),
                PLACEHOLDER,
            )
            .unwrap()
            .into_event(EventSource::Donation, None)
            .payload
        }

        #[test]
        fn decodes_event_built_from_announced_donation() {
            let announced = DonationReceived::announce(
                &donation(Donor::Hidden, DonationOrigin::Test),
                PLACEHOLDER,
            )
            .unwrap();
            let event = announced.clone().into_event(EventSource::Donation, None);

            assert_eq!(DonationReceived::from_event(&event), Some(announced));
        }

        #[rstest]
        #[case::invalid_currency("currency", serde_json::json!("UAH1"))]
        #[case::negative_amount("amount_micros", serde_json::json!(-1))]
        fn rejects_invalid_field(#[case] field: &str, #[case] value: serde_json::Value) {
            let mut payload = valid_payload();
            payload[field] = value;
            let event = Event::new(EventSource::Donation, DONATION_RECEIVED_KIND, payload);

            assert_eq!(DonationReceived::from_event(&event), None);
        }
    }

    #[test]
    fn debug_never_prints_donor_name_or_message() {
        let announced = DonationReceived::announce(
            &donation(Donor::Named(DONOR_NAME.to_owned()), DonationOrigin::Live),
            PLACEHOLDER,
        )
        .unwrap();

        let rendered = format!("{announced:?}");

        assert!(
            !rendered.contains(DONOR_NAME) && !rendered.contains(MESSAGE),
            "{rendered}"
        );
    }
}
