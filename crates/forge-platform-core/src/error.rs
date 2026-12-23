use std::time::Duration;

use forge_events::FailedDelivery;
use forge_net::RateLimitError;
use thiserror::Error;

use crate::endpoints::EndpointRefusal;
use crate::sender::SenderPreference;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAuthEnd {
    Cancelled,
    Denied,
    Expired,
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

impl PlatformError {
    pub fn failed_delivery(&self) -> FailedDelivery {
        match self {
            Self::Network { .. }
            | Self::MalformedResponse { .. }
            | Self::Serialization(_)
            | Self::Internal { .. } => FailedDelivery::Unconfirmed,
            Self::Http { status, .. } if !forge_net::status::is_client_error(*status) => {
                FailedDelivery::Unconfirmed
            }
            Self::Http { .. }
            | Self::Refused { .. }
            | Self::UnknownSender { .. }
            | Self::Auth { .. }
            | Self::DeviceAuthEnded(_)
            | Self::LoopbackPortInUse { .. }
            | Self::ReauthRequired { .. }
            | Self::RateLimited { .. }
            | Self::RateLimitExhausted
            | Self::QuotaExhausted
            | Self::Unsupported { .. }
            | Self::Io(_)
            | Self::Storage { .. }
            | Self::EndpointOverrideRefused { .. } => FailedDelivery::NotDelivered,
        }
    }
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
    use super::*;

    fn http(status: u16) -> PlatformError {
        PlatformError::Http {
            status,
            body: String::new(),
        }
    }

    fn reason() -> String {
        "x".to_owned()
    }

    #[test]
    fn a_send_the_platform_refused_is_not_delivered() {
        for error in [
            http(400),
            http(403),
            http(429),
            http(499),
            PlatformError::Refused { reason: reason() },
            PlatformError::Auth { reason: reason() },
            PlatformError::ReauthRequired { platform: reason() },
            PlatformError::RateLimited {
                retry_after: Duration::from_secs(1),
            },
            PlatformError::RateLimitExhausted,
            PlatformError::QuotaExhausted,
            PlatformError::UnknownSender { raw: reason() },
        ] {
            assert_eq!(
                error.failed_delivery(),
                FailedDelivery::NotDelivered,
                "{error:?}"
            );
        }
    }

    #[test]
    fn a_send_whose_fate_the_reply_does_not_settle_is_unconfirmed() {
        for error in [
            http(500),
            http(503),
            http(399),
            http(0),
            PlatformError::Network { reason: reason() },
            PlatformError::MalformedResponse { reason: reason() },
            PlatformError::Internal { reason: reason() },
            PlatformError::Serialization(serde_json::from_str::<u8>("x").unwrap_err()),
        ] {
            assert_eq!(
                error.failed_delivery(),
                FailedDelivery::Unconfirmed,
                "{error:?}"
            );
        }
    }

    #[test]
    fn reauth_required_carries_platform_name() {
        let e = PlatformError::ReauthRequired {
            platform: "twitch".into(),
        };
        let msg = e.to_string();
        assert!(msg.contains("twitch"), "expected platform name in: {msg}");
    }

    #[test]
    fn http_error_display_names_status_and_class_and_never_the_body() {
        for (status, rendered) in [
            (401, "HTTP 401 (client error)"),
            (503, "HTTP 503 (server error)"),
            (0, "HTTP 0 (unexpected status)"),
        ] {
            let e = PlatformError::Http {
                status,
                body: "token=abc123".into(),
            };
            assert_eq!(e.to_string(), rendered);
        }
    }

    #[test]
    fn refused_error_display_is_its_reason_without_a_status_prefix() {
        let e = PlatformError::Refused {
            reason: "ids list is empty".into(),
        };
        assert_eq!(e.to_string(), "ids list is empty");
    }
}
