use forge_platform_core::parse_timestamp_logged;
use forge_types::{ArgStack, Variant};

pub(crate) fn variant(text: &str) -> Option<Variant> {
    parse_timestamp_logged("twitch", text).map(Variant::Datetime)
}

pub(crate) fn variant_of(value: Option<&serde_json::Value>) -> Option<Variant> {
    value.and_then(|raw| raw.as_str()).and_then(variant)
}

pub(crate) fn set(stack: ArgStack, name: &str, value: Option<Variant>) -> ArgStack {
    match value {
        Some(value) => stack.set(name.to_owned(), value),
        None => stack,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rstest::rstest;
    use time::OffsetDateTime;
    use time::format_description::well_known::Rfc3339;

    pub(crate) fn instant(rfc3339: &str) -> Variant {
        Variant::Datetime(OffsetDateTime::parse(rfc3339, &Rfc3339).unwrap())
    }

    mod variant_of {
        use super::*;

        #[test]
        fn returns_datetime_for_readable_text() {
            let wire = serde_json::json!("2026-06-13T21:00:00+03:00");
            assert_eq!(
                variant_of(Some(&wire)),
                Some(instant("2026-06-13T18:00:00Z"))
            );
        }

        #[rstest]
        #[case::absent(None)]
        #[case::null(Some(serde_json::Value::Null))]
        #[case::unix_seconds_number(Some(serde_json::json!(1_781_373_600)))]
        #[case::unreadable_text(Some(serde_json::json!("soon")))]
        fn returns_none_without_readable_text(#[case] wire: Option<serde_json::Value>) {
            assert_eq!(variant_of(wire.as_ref()), None);
        }
    }
}
