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
