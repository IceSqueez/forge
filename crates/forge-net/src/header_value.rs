pub fn is_valid_header_value(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte == b'\t' || (b' '..DELETE).contains(&byte))
}

const DELETE: u8 = 0x7f;

#[cfg(test)]
mod tests {
    mod is_valid_header_value {
        use reqwest::header::HeaderValue;
        use rstest::rstest;

        use super::super::is_valid_header_value;

        #[test]
        fn matches_http_header_parser() {
            for code in (0_u32..=0x0800).chain([0xFEFF, 0x1F600]) {
                let Some(character) = char::from_u32(code) else {
                    continue;
                };
                let value = format!("tok{character}en");
                assert_eq!(
                    is_valid_header_value(&value),
                    HeaderValue::from_str(&value).is_ok(),
                    "U+{code:04X}"
                );
            }
        }

        #[rstest]
        #[case::empty("", true)]
        #[case::tab("\t", true)]
        #[case::unit_separator("\u{1f}", false)]
        #[case::space(" ", true)]
        #[case::tilde("~", true)]
        #[case::delete("\u{7f}", false)]
        #[case::c1_control("\u{80}", false)]
        #[case::crlf("\r\n", false)]
        fn classifies_control_boundary(#[case] value: &str, #[case] valid: bool) {
            assert_eq!(is_valid_header_value(value), valid);
        }
    }
}
