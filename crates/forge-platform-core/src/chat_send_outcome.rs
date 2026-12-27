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
    use rstest::rstest;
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

    mod dispatch_failed {
        use super::*;

        #[rstest]
        #[case::budget_exhausted(GatewayFailure::BudgetExhausted { retry_after: None })]
        #[case::address_refused(GatewayFailure::AddressRefused(HostRejection::PrivateOrSpecial))]
        #[case::invalid_request(GatewayFailure::InvalidRequest(InvalidRequest::MalformedUrl))]
        #[case::unauthorized(GatewayFailure::Unauthorized { excerpt: BodyExcerpt::default() })]
        #[case::forbidden(GatewayFailure::Forbidden { excerpt: BodyExcerpt::default() })]
        #[case::not_found(GatewayFailure::NotFound { excerpt: BodyExcerpt::default() })]
        #[case::rate_limited_429(rate_limited(429))]
        #[case::rejected_lowest_client_status(rejected(400))]
        #[case::rejected_highest_client_status(rejected(499))]
        #[case::unexpected_lowest_client_status(unexpected(400))]
        #[case::unexpected_highest_client_status(unexpected(499))]
        fn is_not_delivered_before_hand_off_or_on_client_error(#[case] failure: GatewayFailure) {
            let delivery = ChatSendFailure::dispatch_failed(&failure, cause()).delivery();
            assert_eq!(delivery, FailedDelivery::NotDelivered);
        }

        #[rstest]
        #[case::server_error_500(server_error(500))]
        #[case::server_error_503(server_error(503))]
        #[case::unexpected_below_client_range(unexpected(399))]
        #[case::unexpected_above_client_range(unexpected(500))]
        #[case::unexpected_redirect(unexpected(302))]
        #[case::rejected_with_server_status(rejected(500))]
        #[case::rate_limited_with_server_status(rate_limited(503))]
        #[case::protocol_not_offered(GatewayFailure::ProtocolNotOffered { excerpt: BodyExcerpt::default() })]
        #[case::response_too_large(GatewayFailure::ResponseTooLarge { cap: 1024 })]
        #[case::cancelled(GatewayFailure::Cancelled)]
        fn is_unconfirmed_after_hand_off_without_client_error(#[case] failure: GatewayFailure) {
            let delivery = ChatSendFailure::dispatch_failed(&failure, cause()).delivery();
            assert_eq!(delivery, FailedDelivery::Unconfirmed);
        }

        #[tokio::test]
        async fn is_unconfirmed_on_transport_failure() {
            let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/chat", closed.local_addr().unwrap());
            drop(closed);
            let failure = forge_net::Gateway::user_directed(true)
                .unwrap()
                .send(forge_net::GatewayRequest::absolute(
                    forge_net::Method::Get,
                    url,
                ))
                .await
                .unwrap_err();

            let delivery = ChatSendFailure::dispatch_failed(&failure, cause()).delivery();

            assert_eq!(
                (matches!(failure, GatewayFailure::Transport(_)), delivery),
                (true, FailedDelivery::Unconfirmed),
                "{failure:?}"
            );
        }
    }

    mod explicit_constructor {
        use super::*;

        #[rstest]
        #[case::before_hand_off(
            ChatSendFailure::before_hand_off(cause()),
            FailedDelivery::NotDelivered
        )]
        #[case::refused(ChatSendFailure::refused(cause()), FailedDelivery::NotDelivered)]
        #[case::unconfirmed(ChatSendFailure::unconfirmed(cause()), FailedDelivery::Unconfirmed)]
        fn carries_its_stated_class(
            #[case] failure: ChatSendFailure,
            #[case] expected: FailedDelivery,
        ) {
            assert_eq!(failure.delivery(), expected);
        }
    }

    mod display {
        use super::*;

        #[test]
        fn shows_exactly_cause_text() {
            let failure = ChatSendFailure::unconfirmed(cause());
            assert_eq!(failure.to_string(), cause().to_string());
        }
    }

    mod sent_flag {
        use super::*;

        #[rstest]
        #[case::explicit_true(Some(json!(true)), SentFlag::Sent)]
        #[case::explicit_false(Some(json!(false)), SentFlag::NotSent)]
        #[case::absent(None, SentFlag::Unconfirmed)]
        #[case::null(Some(json!(null)), SentFlag::Unconfirmed)]
        #[case::string_true(Some(json!("true")), SentFlag::Unconfirmed)]
        #[case::number_one(Some(json!(1)), SentFlag::Unconfirmed)]
        #[case::number_zero(Some(json!(0)), SentFlag::Unconfirmed)]
        #[case::nested_object(Some(json!({ "is_sent": true })), SentFlag::Unconfirmed)]
        fn reads_only_explicit_boolean_as_decided(
            #[case] flag: Option<serde_json::Value>,
            #[case] expected: SentFlag,
        ) {
            assert_eq!(SentFlag::read(flag.as_ref()), expected);
        }
    }
}
