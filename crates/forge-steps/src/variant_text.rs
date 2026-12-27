use forge_types::Variant;

pub(super) fn parse_variant(s: &str) -> Variant {
    if let Ok(i) = s.parse::<i64>() {
        return Variant::Int(i);
    }
    if let Ok(f) = s.parse::<f64>()
        && let Ok(v) = Variant::float(f)
    {
        return v;
    }
    if s.eq_ignore_ascii_case("true") {
        return Variant::Bool(true);
    }
    if s.eq_ignore_ascii_case("false") {
        return Variant::Bool(false);
    }
    Variant::String(s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod parse_variant {
        use super::*;

        #[rstest]
        #[case::int("42", Variant::Int(42))]
        #[case::negative_int("-7", Variant::Int(-7))]
        #[case::float("3.99", Variant::Float(3.99))]
        #[case::lowercase_true("true", Variant::Bool(true))]
        #[case::uppercase_true("TRUE", Variant::Bool(true))]
        #[case::lowercase_false("false", Variant::Bool(false))]
        #[case::capitalized_false("False", Variant::Bool(false))]
        #[case::word("hello", Variant::String("hello".to_owned()))]
        #[case::empty("", Variant::String(String::new()))]
        #[case::nan("NaN", Variant::String("NaN".to_owned()))]
        #[case::infinity("inf", Variant::String("inf".to_owned()))]
        fn infers_type_from_text(#[case] text: &str, #[case] expected: Variant) {
            assert_eq!(super::super::parse_variant(text), expected);
        }
    }
}
