use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

pub fn datetime_to_text(value: &OffsetDateTime) -> String {
    value.format(&Rfc3339).unwrap_or_else(|_| value.to_string())
}

pub fn datetime_from_text(text: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(text.trim(), &Rfc3339).ok()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

    use super::*;
    use crate::variant::Variant;

    fn at(year: i32, nanos: u32, offset: (i8, i8, i8)) -> OffsetDateTime {
        PrimitiveDateTime::new(
            Date::from_calendar_date(year, Month::March, 5).unwrap(),
            Time::from_hms_nano(14, 7, 9, nanos).unwrap(),
        )
        .assume_offset(UtcOffset::from_hms(offset.0, offset.1, offset.2).unwrap())
    }

    mod to_text {
        use super::*;

        #[rstest]
        #[case::utc(at(2026, 0, (0, 0, 0)), "2026-03-05T14:07:09Z")]
        #[case::negative_half_hour_offset(at(2026, 0, (-5, -30, 0)), "2026-03-05T14:07:09-05:30")]
        #[case::year_zero(at(0, 0, (0, 0, 0)), "0000-03-05T14:07:09Z")]
        fn renders_rfc3339(#[case] value: OffsetDateTime, #[case] expected: &str) {
            assert_eq!(datetime_to_text(&value), expected);
        }

        #[test]
        fn falls_back_when_rfc3339_cannot_express_value() {
            let value: OffsetDateTime = at(-1, 0, (0, 0, 0));
            let expected: &str = "-0001-03-05 14:07:09.0 +00:00:00";
            assert_eq!(datetime_to_text(&value), expected);
        }
    }

    mod variant_renderer {
        use super::*;

        fn fallback_value() -> Variant {
            Variant::Datetime(at(-1, 0, (0, 0, 0)))
        }

        #[test]
        fn display_writes_shared_text() {
            assert_eq!(
                fallback_value().to_string(),
                "-0001-03-05 14:07:09.0 +00:00:00"
            );
        }

        #[test]
        fn plain_json_writes_shared_text() {
            assert_eq!(
                fallback_value().to_plain_json(),
                serde_json::Value::String("-0001-03-05 14:07:09.0 +00:00:00".to_owned())
            );
        }
    }

    mod from_text {
        use super::*;

        #[rstest]
        #[case::canonical("2026-03-05T14:07:09Z", at(2026, 0, (0, 0, 0)))]
        #[case::padded("  2026-03-05T14:07:09Z\n", at(2026, 0, (0, 0, 0)))]
        #[case::positive_offset("2026-03-05T14:07:09+03:00", at(2026, 0, (3, 0, 0)))]
        fn reads_tolerated_spelling_after_trimming(
            #[case] raw: &str,
            #[case] expected: OffsetDateTime,
        ) {
            let parsed = datetime_from_text(raw).unwrap();
            assert_eq!((parsed, parsed.offset()), (expected, expected.offset()));
        }

        #[rstest]
        #[case::blank("   ")]
        #[case::no_offset("2026-03-05T14:07:09")]
        fn rejects_text_not_naming_instant_with_offset(#[case] raw: &str) {
            assert_eq!(datetime_from_text(raw), None);
        }

        #[rstest]
        #[case::negative_half_hour_offset(at(2026, 0, (-5, -30, 0)))]
        #[case::one_nanosecond(at(2026, 1, (0, 0, 0)))]
        #[case::year_zero(at(0, 0, (0, 0, 0)))]
        fn reads_back_to_text_output_with_offset_intact(#[case] value: OffsetDateTime) {
            let back = datetime_from_text(&datetime_to_text(&value)).unwrap();
            assert_eq!((back, back.offset()), (value, value.offset()));
        }
    }
}
