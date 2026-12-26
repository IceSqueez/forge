use forge_net::GatewayFailure;
use forge_platform_core::ChatSendFailure;

use crate::error::TwitchError;
use crate::helix::{HelixFailure, HelixStage};

#[derive(Debug)]
enum SendVerdict {
    BeforeHandOff,
    Refused,
    Unconfirmed,
    Dispatched(Box<GatewayFailure>),
}

#[derive(Debug)]
pub struct UndeliveredChat {
    verdict: SendVerdict,
    pub(crate) error: TwitchError,
}

impl UndeliveredChat {
    pub(crate) fn before_hand_off(error: TwitchError) -> Self {
        Self::judged(SendVerdict::BeforeHandOff, error)
    }

    pub(crate) fn refused(error: TwitchError) -> Self {
        Self::judged(SendVerdict::Refused, error)
    }

    pub(crate) fn unconfirmed(error: TwitchError) -> Self {
        Self::judged(SendVerdict::Unconfirmed, error)
    }

    pub(crate) fn helix(failure: HelixFailure) -> Self {
        let (stage, error) = failure.into_parts();
        let verdict = match stage {
            HelixStage::NotSent => SendVerdict::BeforeHandOff,
            HelixStage::Refused => SendVerdict::Refused,
            HelixStage::Dispatched(failure) => SendVerdict::Dispatched(failure),
            HelixStage::Unreadable => SendVerdict::Unconfirmed,
        };
        Self::judged(verdict, error)
    }

    fn judged(verdict: SendVerdict, error: TwitchError) -> Self {
        Self { verdict, error }
    }

    pub(crate) fn relabel(self, relabel: impl FnOnce(TwitchError) -> TwitchError) -> Self {
        Self::judged(self.verdict, relabel(self.error))
    }

    pub(crate) fn into_failure(self) -> ChatSendFailure {
        let cause = self.error.into_platform_error();
        match self.verdict {
            SendVerdict::BeforeHandOff => ChatSendFailure::before_hand_off(cause),
            SendVerdict::Refused => ChatSendFailure::refused(cause),
            SendVerdict::Unconfirmed => ChatSendFailure::unconfirmed(cause),
            SendVerdict::Dispatched(failure) => ChatSendFailure::dispatch_failed(&failure, cause),
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_events::FailedDelivery;

    use super::*;

    fn delivery_after(stage: HelixStage) -> FailedDelivery {
        UndeliveredChat::helix(HelixFailure::staged(
            stage,
            TwitchError::Transport("reset".to_owned()),
        ))
        .into_failure()
        .delivery()
    }

    #[test]
    fn a_helix_failure_is_classed_by_how_far_the_request_got() {
        let cases = [
            (HelixStage::NotSent, FailedDelivery::NotDelivered),
            (HelixStage::Refused, FailedDelivery::NotDelivered),
            (
                HelixStage::Dispatched(Box::new(GatewayFailure::Cancelled)),
                FailedDelivery::Unconfirmed,
            ),
            (HelixStage::Unreadable, FailedDelivery::Unconfirmed),
        ];

        for (stage, expected) in cases {
            let label = format!("{stage:?}");
            assert_eq!(delivery_after(stage), expected, "{label}");
        }
    }

    #[test]
    fn relabelling_the_cause_keeps_the_delivery_class() {
        let relabelled = UndeliveredChat::unconfirmed(TwitchError::Transport("reset".to_owned()))
            .relabel(|_| TwitchError::NotConnected)
            .into_failure();

        assert_eq!(relabelled.delivery(), FailedDelivery::Unconfirmed);
    }
}
