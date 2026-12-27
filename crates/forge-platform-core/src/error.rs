use std::time::Duration;

use forge_net::RateLimitError;
use thiserror::Error;

use crate::endpoints::EndpointRefusal;
use crate::sender::SenderPreference;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAuthEnd {
    Cancelled,
    Denied,
    Expired,
    Refused,
}

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("network failure: {reason}")]
    Network { reason: String },

    #[error("HTTP {status} ({})", forge_net::status_class(*status))]
    Http { status: u16, body: String },

    #[error("{reason}")]
    Refused { reason: String },

    #[error("unknown sender \"{raw}\"; valid senders: {}", SenderPreference::WIRE_NAMES.join(", "))]
    UnknownSender { raw: String },

    #[error("authentication failure: {reason}")]
    Auth { reason: String },

    #[error("device authorization ended: {0:?}")]
    DeviceAuthEnded(DeviceAuthEnd),

    #[error("loopback port {port} is already in use; another forge instance may be running")]
    LoopbackPortInUse { port: u16 },

    #[error("re-authentication required for platform '{platform}'")]
    ReauthRequired { platform: String },

    #[error("rate limited by platform; retry after {}s", retry_after.as_secs())]
    RateLimited { retry_after: Duration },

    #[error("client-side rate limit exhausted; no budget remaining")]
    RateLimitExhausted,

    #[error("daily API quota exhausted")]
    QuotaExhausted,

    #[error("feature '{feature}' is not supported by this platform")]
    Unsupported { feature: String },

    #[error("malformed response: {reason}")]
    MalformedResponse { reason: String },

    #[error("payload deserialization failed: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("local I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("local storage failure: {reason}")]
    Storage { reason: String },

    #[error("internal failure: {reason}")]
    Internal { reason: String },

    #[error("endpoint override {variable} refused: {reason}")]
    EndpointOverrideRefused {
        variable: &'static str,
        reason: EndpointRefusal,
    },
}

impl From<RateLimitError> for PlatformError {
    fn from(error: RateLimitError) -> Self {
        match error {
            RateLimitError::Exhausted => Self::RateLimitExhausted,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod display {
        use super::*;

        #[test]
        fn reauth_required_names_platform() {
            let e = PlatformError::ReauthRequired {
                platform: "twitch".into(),
            };
            assert!(e.to_string().contains("twitch"), "{e}");
        }

        #[rstest]
        #[case::client_error(401, "HTTP 401 (client error)")]
        #[case::server_error(503, "HTTP 503 (server error)")]
        #[case::unexpected_status(0, "HTTP 0 (unexpected status)")]
        fn http_shows_status_class_never_body(#[case] status: u16, #[case] rendered: &str) {
            let e = PlatformError::Http {
                status,
                body: "token=abc123".into(),
            };
            assert_eq!(e.to_string(), rendered);
        }

        #[test]
        fn refused_shows_reason_without_status_prefix() {
            let e = PlatformError::Refused {
                reason: "ids list is empty".into(),
            };
            assert_eq!(e.to_string(), "ids list is empty");
        }
    }
}
