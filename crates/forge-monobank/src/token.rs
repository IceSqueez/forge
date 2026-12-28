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

        use crate::error::MonobankError;
        use crate::token::parse_token;

        const RAW: &str = "uMono-secret-token-value";

        #[test]
        fn trims_surrounding_whitespace() {
            let token = parse_token(&format!("  {RAW}\n")).ok();
            assert_eq!(token.as_ref().map(Secret::expose), Some(RAW));
        }

        #[test]
        fn rejects_blank_input_as_missing() {
            assert!(matches!(
                parse_token("   "),
                Err(MonobankError::MissingToken)
            ));
        }

        #[test]
        fn rejects_header_unsafe_text_as_malformed() {
            assert!(matches!(
                parse_token("tok\nen"),
                Err(MonobankError::MalformedToken)
            ));
        }
    }
}
