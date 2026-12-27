use forge_types::{CurrencyCode, Donation, DonationOrigin, Donor, IntegrationId, MoneyAmount};
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use time::{OffsetDateTime, UtcOffset};

use crate::error::DonatelloError;
use crate::wire::DonateWire;

pub const DONATELLO_ASSUMED_TIME_ZONE: &str = "Europe/Kyiv";

const CREATED_AT_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

pub(crate) fn donation_from_wire(
    provider: &IntegrationId,
    wire: DonateWire,
    origin: DonationOrigin,
) -> Result<Donation, DonatelloError> {
    let invalid = |reason: String| DonatelloError::InvalidDonation {
        donation_id: wire.pub_id.clone(),
        reason,
    };
    let currency =
        CurrencyCode::parse(&wire.currency).map_err(|error| invalid(error.to_string()))?;
    let amount = MoneyAmount::parse_decimal(&wire.amount.as_text(), currency)
        .map_err(|error| invalid(error.to_string()))?;
    let occurred_at =
        created_at_instant(&wire.created_at).map_err(|error| invalid(error.to_string()))?;
    let donor = if wire.is_published == Some(false) {
        Donor::Hidden
    } else {
        Donor::named(wire.client_name.as_deref().unwrap_or_default())
    };
    let message = wire
        .message
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    Ok(Donation {
        provider: provider.clone(),
        donation_id: wire.pub_id,
        donor,
        message,
        amount,
        occurred_at,
        origin,
    })
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CreatedAtError {
    #[error("createdAt {0:?} is not YYYY-MM-DD HH:MM:SS")]
    Malformed(String),

    #[error("time zone {DONATELLO_ASSUMED_TIME_ZONE} is unknown")]
    UnknownTimeZone,

    #[error("createdAt {0:?} does not exist in {DONATELLO_ASSUMED_TIME_ZONE}")]
    NonexistentLocalTime(String),

    #[error("offset of createdAt {0:?} is out of range")]
    OffsetOutOfRange(String),

    #[error("createdAt {0:?} is out of range")]
    OutOfRange(String),
}

pub(crate) fn created_at_instant(text: &str) -> Result<OffsetDateTime, CreatedAtError> {
    let wall_clock = DateTime::strptime(CREATED_AT_FORMAT, text.trim())
        .map_err(|_| CreatedAtError::Malformed(text.to_owned()))?;
    let zone =
        TimeZone::get(DONATELLO_ASSUMED_TIME_ZONE).map_err(|_| CreatedAtError::UnknownTimeZone)?;
    let zoned = wall_clock
        .to_zoned_datetime(zone)
        .map_err(|_| CreatedAtError::NonexistentLocalTime(text.to_owned()))?;
    let offset = UtcOffset::from_whole_seconds(zoned.offset().seconds())
        .map_err(|_| CreatedAtError::OffsetOutOfRange(text.to_owned()))?;
    OffsetDateTime::from_unix_timestamp(zoned.timestamp().as_second())
        .map(|instant| instant.to_offset(offset))
        .map_err(|_| CreatedAtError::OutOfRange(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use forge_types::{Donation, DonationOrigin, IntegrationId};
    use serde_json::{Value, json};

    use super::donation_from_wire;
    use crate::error::DonatelloError;
    use crate::wire::DonateWire;

    const DONOR_NAME: &str = "Secret Donor Name";
    const MESSAGE: &str = "private donor message";

    fn record(overrides: Value) -> Value {
        let mut record = json!({
            "pubId": "D-1",
            "clientName": DONOR_NAME,
            "message": MESSAGE,
            "amount": "100",
            "currency": "UAH",
            "goal": "",
            "isPublished": true,
            "createdAt": "2026-07-01 12:00:00",
        });
        for (key, value) in overrides.as_object().unwrap() {
            record[key] = value.clone();
        }
        record
    }

    fn normalize(overrides: Value) -> Result<Donation, DonatelloError> {
        let wire: DonateWire = serde_json::from_value(record(overrides)).unwrap();
        donation_from_wire(
            &IntegrationId::from_static("donatello"),
            wire,
            DonationOrigin::Live,
        )
    }

    mod amount {
        use rstest::rstest;
        use serde_json::{Value, json};

        use super::normalize;

        #[rstest]
        #[case::whole_string(json!("100"), 100_000_000)]
        #[case::decimal_string(json!("100.50"), 100_500_000)]
        #[case::padded_string(json!(" 7 "), 7_000_000)]
        #[case::json_integer(json!(100), 100_000_000)]
        #[case::json_float(json!(100.5), 100_500_000)]
        fn parses_to_micros(#[case] amount: Value, #[case] micros: u64) {
            let donation = normalize(json!({ "amount": amount })).unwrap();

            assert_eq!(donation.amount.micros(), micros);
        }
    }

    mod currency {
        use serde_json::json;

        use super::normalize;

        #[test]
        fn is_upper_cased() {
            let donation = normalize(json!({ "currency": "usd" })).unwrap();

            assert_eq!(donation.amount.currency().as_str(), "USD");
        }
    }

    mod created_at {
        use rstest::rstest;
        use serde_json::json;
        use time::OffsetDateTime;
        use time::macros::datetime;

        use super::normalize;
        use crate::normalize::{CreatedAtError, created_at_instant};

        #[rstest]
        #[case::winter("2026-01-15 12:00:00", datetime!(2026-01-15 10:00:00 UTC))]
        #[case::summer("2026-07-01 12:00:00", datetime!(2026-07-01 09:00:00 UTC))]
        #[case::before_spring_shift("2026-03-29 02:59:59", datetime!(2026-03-29 00:59:59 UTC))]
        #[case::after_spring_shift("2026-03-29 04:00:00", datetime!(2026-03-29 01:00:00 UTC))]
        #[case::before_autumn_shift("2026-10-25 02:59:59", datetime!(2026-10-24 23:59:59 UTC))]
        #[case::after_autumn_shift("2026-10-25 04:00:00", datetime!(2026-10-25 02:00:00 UTC))]
        #[case::padded(" 2026-07-01 12:00:00 ", datetime!(2026-07-01 09:00:00 UTC))]
        fn reads_as_kyiv_wall_clock(#[case] created_at: &str, #[case] instant: OffsetDateTime) {
            let donation = normalize(json!({ "createdAt": created_at })).unwrap();

            assert_eq!(donation.occurred_at, instant);
        }

        #[rstest]
        #[case::spring_gap("2026-03-29 03:30:00", datetime!(2026-03-29 01:30:00 UTC))]
        #[case::autumn_fold("2026-10-25 03:30:00", datetime!(2026-10-25 00:30:00 UTC))]
        fn keeps_ambiguous_local_time(#[case] created_at: &str, #[case] instant: OffsetDateTime) {
            let donation = normalize(json!({ "createdAt": created_at })).unwrap();

            assert_eq!(donation.occurred_at, instant);
        }

        #[test]
        fn iso_text_is_malformed_with_untrimmed_text() {
            assert!(matches!(
                created_at_instant(" 2026-10-31T12:00:00Z "),
                Err(CreatedAtError::Malformed(text)) if text == " 2026-10-31T12:00:00Z "
            ));
        }
    }

    mod donation_from_wire {
        use rstest::rstest;
        use serde_json::{Value, json};

        use super::{DONOR_NAME, MESSAGE, normalize};
        use crate::error::DonatelloError;

        #[rstest]
        #[case::long_currency(json!({ "currency": "UAHX" }))]
        #[case::empty_currency(json!({ "currency": "" }))]
        #[case::non_numeric_amount(json!({ "amount": "abc" }))]
        #[case::negative_amount(json!({ "amount": "-5" }))]
        #[case::comma_decimal_amount(json!({ "amount": "1,5" }))]
        #[case::iso_created_at(json!({ "createdAt": "2026-07-01T12:00:00" }))]
        #[case::impossible_date(json!({ "createdAt": "2026-02-30 12:00:00" }))]
        #[case::empty_created_at(json!({ "createdAt": "" }))]
        fn rejects_unreadable_field_naming_donation_id(#[case] overrides: Value) {
            let error = normalize(overrides).unwrap_err();

            assert!(
                matches!(&error, DonatelloError::InvalidDonation { donation_id, .. } if donation_id == "D-1"),
                "{error:?}"
            );
        }

        #[rstest]
        #[case::display(|error: &DonatelloError| error.to_string())]
        #[case::debug(|error: &DonatelloError| format!("{error:?}"))]
        fn rejection_omits_donor_text(#[case] render: fn(&DonatelloError) -> String) {
            let rendered = render(&normalize(json!({ "currency": "UAHX" })).unwrap_err());

            assert!(
                !rendered.contains(DONOR_NAME) && !rendered.contains(MESSAGE),
                "{rendered}"
            );
        }
    }

    mod donor {
        use forge_types::{Donation, Donor};
        use rstest::rstest;
        use serde_json::{Value, json};

        use super::{DONOR_NAME, normalize};

        #[test]
        fn is_hidden_when_unpublished() {
            let donation = normalize(json!({ "isPublished": false })).unwrap();

            assert_eq!(donation.donor, Donor::Hidden);
        }

        #[rstest]
        #[case::serialized(|donation: &Donation| serde_json::to_string(donation).unwrap())]
        #[case::debug(|donation: &Donation| format!("{donation:?}"))]
        fn name_absent_from_output_when_unpublished(#[case] render: fn(&Donation) -> String) {
            let donation = normalize(json!({ "isPublished": false })).unwrap();

            assert!(!render(&donation).contains(DONOR_NAME));
        }

        #[rstest]
        #[case::published(json!({}), Donor::Named(DONOR_NAME.to_owned()))]
        #[case::published_flag_null(json!({ "isPublished": null }), Donor::Named(DONOR_NAME.to_owned()))]
        #[case::trimmed_name(json!({ "clientName": "  Олена  " }), Donor::Named("Олена".to_owned()))]
        #[case::empty_is_anonymous(json!({ "clientName": "" }), Donor::Anonymous)]
        #[case::blank_is_anonymous(json!({ "clientName": "   " }), Donor::Anonymous)]
        #[case::null_is_anonymous(json!({ "clientName": null }), Donor::Anonymous)]
        fn resolves_from_client_name(#[case] overrides: Value, #[case] donor: Donor) {
            assert_eq!(normalize(overrides).unwrap().donor, donor);
        }
    }

    mod message {
        use rstest::rstest;
        use serde_json::{Value, json};

        use super::normalize;

        #[rstest]
        #[case::trimmed(json!(" thanks! "), Some("thanks!"))]
        #[case::empty_is_none(json!(""), None)]
        #[case::blank_is_none(json!(" \n "), None)]
        #[case::null_is_none(json!(null), None)]
        fn normalizes_text(#[case] message: Value, #[case] expected: Option<&str>) {
            let donation = normalize(json!({ "message": message })).unwrap();

            assert_eq!(donation.message.as_deref(), expected);
        }
    }
}
