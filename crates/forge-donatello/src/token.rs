use forge_platform_core::parse_header_token;
use forge_types::Secret;

use crate::error::DonatelloError;

pub(crate) fn parse_token(raw: &str) -> Result<Secret, DonatelloError> {
    parse_header_token(
        raw,
        DonatelloError::MissingToken,
        DonatelloError::MalformedToken,
    )
}

#[cfg(test)]
mod tests {
    mod parse_token {
        use forge_types::Secret;
        use rstest::rstest;

        use crate::error::DonatelloError;
        use crate::token::parse_token;

        #[rstest]
        #[case::padded("  dn-secret-token-value\n", "dn-secret-token-value")]
        #[case::inner_tab("tok\ten", "tok\ten")]
        fn accepts_header_safe_text(#[case] raw: &str, #[case] expected: &str) {
            let token = parse_token(raw).ok();

            assert_eq!(token.as_ref().map(Secret::expose), Some(expected));
        }

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::newline_tab("\n\t")]
        fn rejects_blank_input_as_missing(#[case] raw: &str) {
            assert!(matches!(
                parse_token(raw),
                Err(DonatelloError::MissingToken)
            ));
        }

        #[rstest]
        #[case::newline("tok\nen")]
        #[case::delete_char("tok\u{7f}en")]
        #[case::nul("tok\0en")]
        #[case::non_ascii("токен-é")]
        fn rejects_header_unsafe_text_as_malformed(#[case] raw: &str) {
            assert!(matches!(
                parse_token(raw),
                Err(DonatelloError::MalformedToken)
            ));
        }
    }
}
