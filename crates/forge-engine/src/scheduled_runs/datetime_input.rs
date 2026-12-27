use forge_types::{Variant, datetime_from_text};
use time::OffsetDateTime;

#[derive(Debug, thiserror::Error)]
pub(super) enum DatetimeInputError {
    #[error("unix timestamp out of range: {0}")]
    TimestampOutOfRange(#[from] time::error::ComponentRange),

    #[error("cannot parse '{0}' as a datetime or unix timestamp")]
    Unreadable(String),
}

pub(super) fn resolve_datetime(
    v: &Variant,
    stack_interp: &str,
) -> Result<OffsetDateTime, DatetimeInputError> {
    if let Some(dt) = v.as_datetime() {
        return Ok(*dt);
    }
    if let Some(secs) = v.as_int() {
        return Ok(OffsetDateTime::from_unix_timestamp(secs)?);
    }
    let s = stack_interp.trim();
    datetime_from_text(s)
        .or_else(|| {
            s.parse::<i64>()
                .ok()
                .and_then(|ts| OffsetDateTime::from_unix_timestamp(ts).ok())
        })
        .ok_or_else(|| DatetimeInputError::Unreadable(s.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use time::UtcOffset;

    fn instant(unix_secs: i64, offset_hours: i8) -> (OffsetDateTime, UtcOffset) {
        let offset = UtcOffset::from_hms(offset_hours, 0, 0).unwrap();
        let at = OffsetDateTime::from_unix_timestamp(unix_secs)
            .unwrap()
            .to_offset(offset);
        (at, offset)
    }

    fn resolved(raw: &Variant, interpolated: &str) -> Result<(OffsetDateTime, UtcOffset), String> {
        resolve_datetime(raw, interpolated)
            .map(|at| (at, at.offset()))
            .map_err(|e| e.to_string())
    }

    fn placeholder() -> Variant {
        Variant::String("%when%".to_owned())
    }

    mod resolve_datetime {
        use super::*;

        #[rstest]
        #[case::typed_datetime(
            Variant::Datetime(instant(1_791_115_200, 0).0),
            "ignored",
            instant(1_791_115_200, 0)
        )]
        #[case::unix_int(Variant::Int(1_791_115_200), "ignored", instant(1_791_115_200, 0))]
        #[case::negative_int(Variant::Int(-1), "", instant(-1, 0))]
        #[case::offset_text(placeholder(), "2026-10-04T15:00:00+03:00", instant(1_791_115_200, 3))]
        #[case::padded_utc_text(
            placeholder(),
            "  2026-10-04T12:00:00Z\n",
            instant(1_791_115_200, 0)
        )]
        #[case::padded_timestamp_text(placeholder(), " 1791115200 ", instant(1_791_115_200, 0))]
        #[case::negative_timestamp_text(placeholder(), "-1", instant(-1, 0))]
        fn reads_accepted_input(
            #[case] raw: Variant,
            #[case] interpolated: &str,
            #[case] expected: (OffsetDateTime, UtcOffset),
        ) {
            assert_eq!(resolved(&raw, interpolated), Ok(expected));
        }

        #[test]
        fn names_trimmed_input_when_neither_datetime_nor_timestamp() {
            let error = resolve_datetime(&placeholder(), "  tomorrow \n")
                .unwrap_err()
                .to_string();

            assert_eq!(
                error,
                "cannot parse 'tomorrow' as a datetime or unix timestamp"
            );
        }

        #[rstest]
        #[case::out_of_range_int(Variant::Int(i64::MAX), "", "out of range")]
        #[case::empty_text(placeholder(), "", "cannot parse ''")]
        #[case::word(placeholder(), "tomorrow", "cannot parse 'tomorrow'")]
        #[case::space_separated(placeholder(), "2026-10-04 12:00:00", "cannot parse")]
        #[case::missing_offset(placeholder(), "2026-10-04T12:00:00", "cannot parse")]
        #[case::overflowing_timestamp(placeholder(), "99999999999999999", "cannot parse")]
        #[case::float(Variant::Float(1.5), "1.5", "cannot parse '1.5'")]
        fn rejects_unreadable_input(
            #[case] raw: Variant,
            #[case] interpolated: &str,
            #[case] reason: &str,
        ) {
            let error = resolve_datetime(&raw, interpolated)
                .unwrap_err()
                .to_string();

            assert!(error.contains(reason), "{error}");
        }
    }
}
