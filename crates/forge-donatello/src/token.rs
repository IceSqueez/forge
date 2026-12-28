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

        use crate::error::DonatelloError;
        use crate::token::parse_token;

        #[test]
        fn accepts_padded_header_safe_text_trimmed() {
            let token = parse_token("  dn-secret-token-value\n").ok();

            assert_eq!(
                token.as_ref().map(Secret::expose),
                Some("dn-secret-token-value")
            );
        }

        #[test]
        fn rejects_blank_input_as_missing() {
            assert!(matches!(
                parse_token("   "),
                Err(DonatelloError::MissingToken)
            ));
        }

        #[test]
        fn rejects_header_unsafe_text_as_malformed() {
            assert!(matches!(
                parse_token("tok\nen"),
                Err(DonatelloError::MalformedToken)
            ));
        }
    }
}
