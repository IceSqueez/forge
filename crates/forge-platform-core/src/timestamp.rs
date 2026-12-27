use forge_types::{Variant, datetime_from_text};
use time::OffsetDateTime;
use time::PrimitiveDateTime;
use time::format_description::well_known::Iso8601;

pub fn parse_timestamp(text: &str) -> Option<OffsetDateTime> {
    datetime_from_text(text).or_else(|| {
        PrimitiveDateTime::parse(text.trim(), &Iso8601::DEFAULT)
            .ok()
            .map(PrimitiveDateTime::assume_utc)
    })
}

pub fn parse_timestamp_logged(platform: &str, text: &str) -> Option<OffsetDateTime> {
    let parsed = parse_timestamp(text);
    if parsed.is_none() {
        tracing::debug!(
            len = text.len(),
            platform,
            "timestamp not parseable, variable omitted"
        );
    }
    parsed
}

pub fn timestamp_variant(value: Option<OffsetDateTime>) -> Option<Variant> {
    value.map(Variant::Datetime)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use rstest::rstest;
    use time::format_description::well_known::Rfc3339;

    use super::*;

    fn instant(rfc3339: &str) -> OffsetDateTime {
        OffsetDateTime::parse(rfc3339, &Rfc3339).unwrap()
    }

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    mod parse_timestamp {
        use super::*;

        #[rstest]
        #[case::utc("2026-06-13T18:00:00Z", "2026-06-13T18:00:00Z")]
        #[case::offset("2026-06-13T21:00:00+03:00", "2026-06-13T18:00:00Z")]
        #[case::nanoseconds("2026-06-13T18:00:00.594466284Z", "2026-06-13T18:00:00.594466284Z")]
        #[case::no_offset("2026-06-13T18:00:00", "2026-06-13T18:00:00Z")]
        #[case::no_offset_fraction("2026-06-13T18:00:00.5", "2026-06-13T18:00:00.5Z")]
        #[case::surrounding_whitespace(" 2026-06-13T18:00:00Z ", "2026-06-13T18:00:00Z")]
        fn returns_instant_it_names(#[case] text: &str, #[case] expected: &str) {
            assert_eq!(super::super::parse_timestamp(text), Some(instant(expected)));
        }

        #[rstest]
        #[case::empty("")]
        #[case::whitespace("   ")]
        #[case::garbage("soon")]
        #[case::date_without_time("2026-06-13")]
        #[case::impossible_date("2026-13-40T00:00:00Z")]
        #[case::unix_seconds_as_text("1781373600")]
        fn returns_none_for_unreadable_text(#[case] text: &str) {
            assert_eq!(super::super::parse_timestamp(text), None);
        }
    }

    mod parse_timestamp_logged {
        use super::*;

        #[test]
        fn logs_unreadable_timestamp_by_length_without_its_text() {
            let captured = Captured::default();
            let writer = captured.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::DEBUG)
                .with_ansi(false)
                .with_writer(move || writer.clone())
                .finish();

            tracing::subscriber::with_default(subscriber, || {
                super::super::parse_timestamp_logged("kick", "viewer-typed-payload")
            });

            let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
            assert!(log.contains("len=20"), "{log}");
            assert!(!log.contains("viewer-typed-payload"), "{log}");
        }
    }
}
