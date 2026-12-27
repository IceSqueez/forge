use std::time::Duration;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ValidationFault {
    #[error("color 0x{color:06X} exceeds 0xFFFFFF")]
    ColorOutOfRange { color: u32 },

    #[error("fields length {count} exceeds {max}")]
    TooManyFields { count: usize, max: usize },

    #[error("{part} length {length} exceeds {max}")]
    PartTooLong {
        part: &'static str,
        length: usize,
        max: usize,
    },

    #[error("total embed text {total} chars exceeds {max}")]
    TotalTooLong { total: usize, max: usize },

    #[error("{part} contains invalid control character")]
    ControlCharacter { part: &'static str },

    #[error("{part} must be an http, https or attachment url")]
    ImageUrlScheme { part: &'static str },

    #[error("message id is not a discord snowflake")]
    MessageIdNotSnowflake,

    #[error("not a discord webhook endpoint")]
    NotWebhookEndpoint,

    #[error("webhook name is empty")]
    WebhookNameEmpty,

    #[error("webhook name {name:?} is already used")]
    WebhookNameTaken { name: String },

    #[error("message content length {length} exceeds {max}")]
    ContentTooLong { length: usize, max: usize },

    #[error("an edit needs content or an embed")]
    NothingToEdit,

    #[error("{0}")]
    BodyEncoding(String),
}

#[derive(Debug, Error)]
pub enum DiscordError {
    #[error("transport error: {0}")]
    Connect(String),

    #[error("rate limited; retry after {:.2}s", retry_after.as_secs_f64())]
    RateLimited { retry_after: Duration },

    #[error("webhook not found: {name:?}")]
    WebhookNotFound { name: String },

    #[error("validation failed: {0}")]
    Validation(ValidationFault),

    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("credential error: {0}")]
    Credential(String),

    #[error("HTTP {status} ({})", forge_net::status_class(*status))]
    BadResponse { status: u16 },
}

impl DiscordError {
    pub(crate) fn reason_token(&self) -> &'static str {
        match self {
            DiscordError::Connect(_) => "network",
            DiscordError::RateLimited { .. } => "rate_limited",
            DiscordError::WebhookNotFound { .. } => "webhook_not_found",
            DiscordError::Validation(_) => "validation_failed",
            DiscordError::Serde(_) => "serialization_error",
            DiscordError::Credential(_) => "credential_error",
            DiscordError::BadResponse { .. } => "http_status",
        }
    }

    pub(crate) fn status_code(&self) -> Option<u16> {
        match self {
            DiscordError::BadResponse { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub(crate) fn detail(&self) -> String {
        match self {
            DiscordError::Connect(msg) => msg.clone(),
            DiscordError::RateLimited { retry_after } => {
                format!("retry after {:.2}s", retry_after.as_secs_f64())
            }
            DiscordError::WebhookNotFound { name } => format!("webhook {name:?} not configured"),
            DiscordError::Validation(fault) => fault.to_string(),
            DiscordError::Serde(err) => err.to_string(),
            DiscordError::Credential(msg) => msg.clone(),
            DiscordError::BadResponse { status, .. } => format!("HTTP {status}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn serde_error() -> DiscordError {
        serde_json::from_str::<serde_json::Value>("{bad}")
            .unwrap_err()
            .into()
    }

    mod bad_response {
        use super::*;

        #[test]
        fn display_names_status_with_class() {
            let e = DiscordError::BadResponse { status: 404 };

            assert_eq!(e.to_string(), "HTTP 404 (client error)");
        }

        #[test]
        fn detail_names_status_only() {
            let e = DiscordError::BadResponse { status: 404 };

            assert_eq!(e.detail(), "HTTP 404");
        }
    }

    mod reason_token {
        use super::*;

        #[rstest]
        #[case::connect(DiscordError::Connect("x".to_owned()), "network")]
        #[case::rate_limited(DiscordError::RateLimited { retry_after: Duration::from_secs(1) }, "rate_limited")]
        #[case::webhook_not_found(DiscordError::WebhookNotFound { name: "a".to_owned() }, "webhook_not_found")]
        #[case::validation(
            DiscordError::Validation(ValidationFault::WebhookNameEmpty),
            "validation_failed"
        )]
        #[case::serde(serde_error(), "serialization_error")]
        #[case::credential(DiscordError::Credential("c".to_owned()), "credential_error")]
        #[case::bad_response(DiscordError::BadResponse { status: 503 }, "http_status")]
        fn names_variant(#[case] err: DiscordError, #[case] token: &str) {
            assert_eq!(err.reason_token(), token);
        }
    }

    mod status_code {
        use super::*;

        #[test]
        fn is_carried_by_bad_response() {
            assert_eq!(
                DiscordError::BadResponse { status: 503 }.status_code(),
                Some(503)
            );
        }

        #[rstest]
        #[case::connect(DiscordError::Connect("x".to_owned()))]
        #[case::rate_limited(DiscordError::RateLimited { retry_after: Duration::from_secs(1) })]
        #[case::webhook_not_found(DiscordError::WebhookNotFound { name: "a".to_owned() })]
        #[case::validation(DiscordError::Validation(ValidationFault::WebhookNameEmpty))]
        #[case::serde(serde_error())]
        #[case::credential(DiscordError::Credential("c".to_owned()))]
        fn is_none_without_http_answer(#[case] err: DiscordError) {
            assert_eq!(err.status_code(), None);
        }
    }
}
