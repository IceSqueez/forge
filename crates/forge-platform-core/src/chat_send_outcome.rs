use forge_events::FailedDelivery;
use forge_net::GatewayFailure;
use thiserror::Error;

use crate::PlatformError;
use crate::chat::SentChat;

pub type ChatSendOutcome = Result<SentChat, ChatSendFailure>;

#[derive(Debug, Error)]
#[error("{cause}")]
pub struct ChatSendFailure {
    delivery: FailedDelivery,
    cause: PlatformError,
}

impl ChatSendFailure {
    pub fn before_hand_off(cause: PlatformError) -> Self {
        Self::classified(FailedDelivery::NotDelivered, cause)
    }

    pub fn refused(cause: PlatformError) -> Self {
        Self::classified(FailedDelivery::NotDelivered, cause)
    }

    pub fn unconfirmed(cause: PlatformError) -> Self {
        Self::classified(FailedDelivery::Unconfirmed, cause)
    }

    pub fn dispatch_failed(failure: &GatewayFailure, cause: PlatformError) -> Self {
        Self::classified(dispatch_delivery(failure), cause)
    }

    pub fn delivery(&self) -> FailedDelivery {
        self.delivery
    }

    pub fn cause(&self) -> &PlatformError {
        &self.cause
    }

    pub fn into_cause(self) -> PlatformError {
        self.cause
    }

    fn classified(delivery: FailedDelivery, cause: PlatformError) -> Self {
        Self { delivery, cause }
    }
}

fn dispatch_delivery(failure: &GatewayFailure) -> FailedDelivery {
    match failure {
        GatewayFailure::BudgetExhausted { .. }
        | GatewayFailure::AddressRefused(_)
        | GatewayFailure::InvalidRequest(_) => FailedDelivery::NotDelivered,
        GatewayFailure::Unauthorized { .. }
        | GatewayFailure::Forbidden { .. }
        | GatewayFailure::NotFound { .. }
        | GatewayFailure::RateLimited { .. }
        | GatewayFailure::ClientRejected { .. }
        | GatewayFailure::ServerError { .. }
        | GatewayFailure::UnexpectedStatus { .. } => answered_delivery(failure.status()),
        GatewayFailure::ProtocolNotOffered { .. }
        | GatewayFailure::ResponseTooLarge { .. }
        | GatewayFailure::Transport(_)
        | GatewayFailure::Cancelled => FailedDelivery::Unconfirmed,
    }
}

fn answered_delivery(status: Option<u16>) -> FailedDelivery {
    if status.is_some_and(forge_net::status::is_client_error) {
        FailedDelivery::NotDelivered
    } else {
        FailedDelivery::Unconfirmed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentFlag {
    Sent,
    NotSent,
    Unconfirmed,
}

impl SentFlag {
    pub fn read(flag: Option<&serde_json::Value>) -> Self {
        match flag.and_then(serde_json::Value::as_bool) {
            Some(true) => Self::Sent,
            Some(false) => Self::NotSent,
            None => Self::Unconfirmed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_net::{BodyExcerpt, HostRejection, InvalidRequest, ThrottleScope};
    use serde_json::json;

    use super::*;

    fn cause() -> PlatformError {
        PlatformError::Refused {
            reason: "channel is in followers-only mode".into(),
        }
    }

    fn rate_limited(status: u16) -> GatewayFailure {
        GatewayFailure::RateLimited {
            status,
            retry_after: Duration::from_secs(1),
            scope: ThrottleScope::Bucket,
            excerpt: BodyExcerpt::default(),
        }
    }

    fn rejected(status: u16) -> GatewayFailure {
        GatewayFailure::ClientRejected {
            status,
            excerpt: BodyExcerpt::default(),
        }
    }

    fn server_error(status: u16) -> GatewayFailure {
        GatewayFailure::ServerError {
            status,
            excerpt: BodyExcerpt::default(),
        }
    }

    fn unexpected(status: u16) -> GatewayFailure {
        GatewayFailure::UnexpectedStatus {
            status,
            excerpt: BodyExcerpt::default(),
        }
    }

    #[test]
    fn dispatch_failure_before_hand_off_or_answered_with_client_error_is_not_delivered() {
        let failures = [
            GatewayFailure::BudgetExhausted { retry_after: None },
            GatewayFailure::AddressRefused(HostRejection::PrivateOrSpecial),
            GatewayFailure::InvalidRequest(InvalidRequest::MalformedUrl),
            GatewayFailure::Unauthorized {
                excerpt: BodyExcerpt::default(),
            },
            GatewayFailure::Forbidden {
                excerpt: BodyExcerpt::default(),
            },
            GatewayFailure::NotFound {
                excerpt: BodyExcerpt::default(),
            },
            rate_limited(429),
            rejected(400),
            rejected(499),
            unexpected(400),
            unexpected(499),
        ];
        for failure in failures {
            let delivery = ChatSendFailure::dispatch_failed(&failure, cause()).delivery();
            assert_eq!(delivery, FailedDelivery::NotDelivered, "{failure:?}");
        }
    }

    #[test]
    fn dispatch_failure_after_hand_off_without_a_client_error_is_unconfirmed() {
        let failures = [
            server_error(500),
            server_error(503),
            unexpected(399),
            unexpected(500),
            unexpected(302),
            rejected(500),
            rate_limited(503),
            GatewayFailure::ProtocolNotOffered {
                excerpt: BodyExcerpt::default(),
            },
            GatewayFailure::ResponseTooLarge { cap: 1024 },
            GatewayFailure::Cancelled,
        ];
        for failure in failures {
            let delivery = ChatSendFailure::dispatch_failed(&failure, cause()).delivery();
            assert_eq!(delivery, FailedDelivery::Unconfirmed, "{failure:?}");
        }
    }

    #[test]
    fn each_explicit_constructor_carries_its_stated_class() {
        let cases = [
            (
                ChatSendFailure::before_hand_off(cause()),
                FailedDelivery::NotDelivered,
            ),
            (
                ChatSendFailure::refused(cause()),
                FailedDelivery::NotDelivered,
            ),
            (
                ChatSendFailure::unconfirmed(cause()),
                FailedDelivery::Unconfirmed,
            ),
        ];
        for (failure, expected) in cases {
            assert_eq!(failure.delivery(), expected, "{failure:?}");
        }
    }

    #[test]
    fn failure_displays_exactly_the_cause_text() {
        let failure = ChatSendFailure::unconfirmed(cause());
        assert_eq!(failure.to_string(), cause().to_string());
    }

    #[test]
    fn sent_flag_reads_only_an_explicit_boolean_as_decided() {
        let cases = [
            (Some(json!(true)), SentFlag::Sent),
            (Some(json!(false)), SentFlag::NotSent),
            (None, SentFlag::Unconfirmed),
            (Some(json!(null)), SentFlag::Unconfirmed),
            (Some(json!("true")), SentFlag::Unconfirmed),
            (Some(json!(1)), SentFlag::Unconfirmed),
            (Some(json!(0)), SentFlag::Unconfirmed),
            (Some(json!({ "is_sent": true })), SentFlag::Unconfirmed),
        ];
        for (flag, expected) in cases {
            assert_eq!(SentFlag::read(flag.as_ref()), expected, "{flag:?}");
        }
    }
}
