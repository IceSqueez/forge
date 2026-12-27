use forge_platform_core::parse_header_token;
use forge_types::Secret;

use crate::error::MonobankError;

pub(crate) fn parse_token(raw: &str) -> Result<Secret, MonobankError> {
    parse_header_token(
        raw,
        MonobankError::MissingToken,
        MonobankError::MalformedToken,
    )
}

#[cfg(test)]
mod tests {
    mod parse_token {
        use forge_types::Secret;
        use rstest::rstest;

        use crate::error::MonobankError;
        use crate::token::parse_token;

        const RAW: &str = "uMono-secret-token-value";

        #[test]
        fn trims_surrounding_whitespace() {
            let token = parse_token(&format!("  {RAW}\n")).ok();
            assert_eq!(token.as_ref().map(Secret::expose), Some(RAW));
        }

        #[test]
        fn keeps_inner_tab() {
            let token = parse_token("tok\ten").ok();
            assert_eq!(token.as_ref().map(Secret::expose), Some("tok\ten"));
        }

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::newline_tab("\n\t")]
        fn rejects_blank_input_as_missing(#[case] raw: &str) {
            assert!(matches!(parse_token(raw), Err(MonobankError::MissingToken)));
        }

        #[rstest]
        #[case::newline("tok\nen")]
        #[case::delete_char("tok\u{7f}en")]
        #[case::nul("tok\0en")]
        #[case::non_ascii("токен-é")]
        fn rejects_header_unsafe_text_as_malformed(#[case] raw: &str) {
            assert!(matches!(
                parse_token(raw),
                Err(MonobankError::MalformedToken)
            ));
        }
    }
}
