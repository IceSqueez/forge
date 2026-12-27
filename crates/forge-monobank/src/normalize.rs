use forge_types::{Donation, DonationOrigin, Donor, IntegrationId};
use time::OffsetDateTime;

use crate::currency;
use crate::error::MonobankError;
use crate::wire::StatementItemWire;

const SENDER_PREFIX: &str = "Від:";

pub(crate) fn donation_from_item(
    provider: &IntegrationId,
    item: StatementItemWire,
    origin: DonationOrigin,
) -> Result<Option<Donation>, MonobankError> {
    let Ok(minor_units) = u64::try_from(item.amount) else {
        return Ok(None);
    };
    if minor_units == 0 {
        return Ok(None);
    }
    let invalid = |reason: String| MonobankError::InvalidDonation {
        donation_id: item.id.clone(),
        reason,
    };
    let currency = currency::from_iso_numeric(item.currency_code).ok_or_else(|| {
        invalid(format!(
            "currency code {} is not supported",
            item.currency_code
        ))
    })?;
    let amount = currency
        .amount(minor_units)
        .map_err(|error| invalid(error.to_string()))?;
    let occurred_at = OffsetDateTime::from_unix_timestamp(item.time)
        .map_err(|_| invalid(format!("time {} is out of range", item.time)))?;
    let donor = Donor::named(&donor_name(
        item.counter_name.as_deref(),
        item.description.as_deref(),
    ));
    let message = item
        .comment
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    Ok(Some(Donation {
        provider: provider.clone(),
        donation_id: item.id,
        donor,
        message,
        amount,
        occurred_at,
        origin,
    }))
}

fn donor_name(counter_name: Option<&str>, description: Option<&str>) -> String {
    counter_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .or_else(|| {
            description
                .and_then(|text| text.trim().strip_prefix(SENDER_PREFIX))
                .map(str::trim)
        })
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use forge_types::{Donation, DonationOrigin, IntegrationId};
    use serde_json::{Value, json};

    use super::donation_from_item;
    use crate::error::MonobankError;
    use crate::wire::StatementItemWire;

    const DONOR_NAME: &str = "Secret Donor Name";
    const COMMENT: &str = "private donor comment";
    const OCCURRED_UNIX: i64 = 1_791_000_000;

    fn item(overrides: Value) -> Value {
        let mut item = json!({
            "id": "TX-1",
            "time": OCCURRED_UNIX,
            "description": format!("Від: {DONOR_NAME}"),
            "amount": 10_000,
            "operationAmount": 10_000,
            "currencyCode": 980,
            "comment": COMMENT,
            "counterName": DONOR_NAME,
            "hold": false,
        });
        for (key, value) in overrides.as_object().unwrap() {
            item[key] = value.clone();
        }
        item
    }

    fn normalize(overrides: Value) -> Result<Option<Donation>, MonobankError> {
        let wire: StatementItemWire = serde_json::from_value(item(overrides)).unwrap();
        donation_from_item(
            &IntegrationId::from_static("monobank"),
            wire,
            DonationOrigin::Live,
        )
    }

    fn donation(overrides: Value) -> Donation {
        normalize(overrides).unwrap().unwrap()
    }

    mod amount {
        use rstest::rstest;
        use serde_json::json;

        use super::{donation, normalize};

        #[rstest]
        #[case::one_kopiyka(1, 980, 10_000, "UAH")]
        #[case::uah(10_000, 980, 100_000_000, "UAH")]
        #[case::usd(12_345, 840, 123_450_000, "USD")]
        #[case::eur(99, 978, 990_000, "EUR")]
        fn converts_minor_units_to_micros_in_iso_currency(
            #[case] amount: i64,
            #[case] currency: i64,
            #[case] micros: u64,
            #[case] code: &str,
        ) {
            let donation = donation(json!({ "amount": amount, "currencyCode": currency }));
            assert_eq!(
                (
                    donation.amount.micros(),
                    donation.amount.currency().as_str()
                ),
                (micros, code)
            );
        }

        #[rstest]
        #[case::zero(0)]
        #[case::minus_one(-1)]
        #[case::outgoing(-10_000)]
        #[case::min_i64(i64::MIN)]
        fn non_positive_is_skipped(#[case] amount: i64) {
            assert!(matches!(normalize(json!({ "amount": amount })), Ok(None)));
        }
    }

    mod occurred_at {
        use serde_json::json;

        use super::{OCCURRED_UNIX, donation};

        #[test]
        fn equals_transaction_unix_time() {
            assert_eq!(
                donation(json!({})).occurred_at.unix_timestamp(),
                OCCURRED_UNIX
            );
        }
    }

    mod donation_from_item {
        use rstest::rstest;
        use serde_json::{Value, json};

        use super::{COMMENT, DONOR_NAME, normalize};
        use crate::error::MonobankError;

        #[rstest]
        #[case::rub_currency(json!({ "currencyCode": 643 }))]
        #[case::zero_currency(json!({ "currencyCode": 0 }))]
        #[case::time_overflow(json!({ "time": i64::MAX }))]
        #[case::amount_overflow(json!({ "amount": i64::MAX }))]
        fn rejects_unreadable_item_naming_id(#[case] overrides: Value) {
            let error = normalize(overrides).unwrap_err();
            assert!(
                matches!(&error, MonobankError::InvalidDonation { donation_id, .. } if donation_id == "TX-1"),
                "{error:?}"
            );
        }

        #[rstest]
        #[case::display(|e: &MonobankError| e.to_string())]
        #[case::debug(|e: &MonobankError| format!("{e:?}"))]
        fn rejection_omits_donor_name_and_comment(#[case] render: fn(&MonobankError) -> String) {
            let error = normalize(json!({ "currencyCode": 643 })).unwrap_err();
            let rendered = render(&error);
            assert!(
                !rendered.contains(DONOR_NAME) && !rendered.contains(COMMENT),
                "{rendered}"
            );
        }
    }

    mod donor {
        use forge_types::Donor;
        use rstest::rstest;
        use serde_json::{Value, json};

        use super::donation;

        fn named(name: &str) -> Donor {
            Donor::Named(name.to_owned())
        }

        #[rstest]
        #[case::counter_name_wins(json!("Олена"), json!("Від: Петро"), named("Олена"))]
        #[case::counter_name_trimmed(json!("  Олена  "), json!(null), named("Олена"))]
        #[case::blank_counter_name_falls_back(json!("   "), json!("Від: Петро"), named("Петро"))]
        #[case::null_counter_name_falls_back(json!(null), json!("Від: Петро"), named("Петро"))]
        #[case::unspaced_prefix(json!(null), json!("  Від:Петро "), named("Петро"))]
        #[case::no_sender_prefix_is_anonymous(json!(null), json!("Поповнення банки"), Donor::Anonymous)]
        #[case::empty_sender_is_anonymous(json!(null), json!("Від: "), Donor::Anonymous)]
        #[case::empty_both_is_anonymous(json!(""), json!(""), Donor::Anonymous)]
        #[case::null_both_is_anonymous(json!(null), json!(null), Donor::Anonymous)]
        fn resolves_name(
            #[case] counter_name: Value,
            #[case] description: Value,
            #[case] expected: Donor,
        ) {
            let donation = donation(json!({
                "counterName": counter_name,
                "description": description,
            }));
            assert_eq!(donation.donor, expected);
        }
    }

    mod message {
        use rstest::rstest;
        use serde_json::{Value, json};

        use super::donation;

        #[rstest]
        #[case::trimmed(json!(" дякую! "), Some("дякую!"))]
        #[case::empty_is_none(json!(""), None)]
        #[case::blank_is_none(json!(" \n "), None)]
        #[case::null_is_none(json!(null), None)]
        fn normalizes_comment(#[case] comment: Value, #[case] expected: Option<&str>) {
            let donation = donation(json!({ "comment": comment }));
            assert_eq!(donation.message.as_deref(), expected);
        }
    }
}
