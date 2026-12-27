use forge_platform_core::{PollError, PollStatusBoard};
use forge_types::{MessageCode, MessageRef};

use crate::error::MonobankError;
use crate::jar::MonobankJar;
use crate::messages;

pub type PollStatus = forge_platform_core::PollStatus<MonobankJar, PollFailure>;
pub(crate) type StatusBoard = PollStatusBoard<MonobankJar, PollFailure>;

struct FailureFacts {
    message: MessageCode,
    label: &'static str,
    banner: Option<MessageCode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollFailure {
    MissingToken,
    TokenRejected,
    TokenUnreadable,
    JarNotSelected,
    JarMissing,
    RateLimited,
    Network,
    ServerError,
    MalformedResponse,
    InvalidDonation,
    Local,
}

impl PollFailure {
    pub fn of(error: &MonobankError) -> Self {
        match error {
            MonobankError::MissingToken => Self::MissingToken,
            MonobankError::MalformedToken => Self::TokenUnreadable,
            MonobankError::Unauthorized => Self::TokenRejected,
            MonobankError::MissingJar | MonobankError::InvalidJarId => Self::JarNotSelected,
            MonobankError::JarNotFound => Self::JarMissing,
            MonobankError::CoolingDown { .. } | MonobankError::RateLimited { .. } => {
                Self::RateLimited
            }
            MonobankError::Http { .. } => Self::ServerError,
            MonobankError::Network { .. } => Self::Network,
            MonobankError::MalformedResponse { .. } => Self::MalformedResponse,
            MonobankError::InvalidDonation { .. } => Self::InvalidDonation,
            MonobankError::Credential { .. }
            | MonobankError::ClientInit { .. }
            | MonobankError::NoRuntime => Self::Local,
        }
    }

    const fn facts(self) -> FailureFacts {
        match self {
            Self::MissingToken => FailureFacts {
                message: messages::FAILURE_MISSING_TOKEN,
                label: "No token",
                banner: Some(messages::LABEL_BANNER_TOKEN_MISSING),
            },
            Self::TokenRejected => FailureFacts {
                message: messages::FAILURE_TOKEN_REJECTED,
                label: "Token rejected",
                banner: Some(messages::LABEL_BANNER_TOKEN_REJECTED),
            },
            Self::TokenUnreadable => FailureFacts {
                message: messages::FAILURE_TOKEN_UNREADABLE,
                label: "Token unreadable",
                banner: Some(messages::LABEL_BANNER_TOKEN_UNREADABLE),
            },
            Self::JarNotSelected => FailureFacts {
                message: messages::FAILURE_JAR_NOT_SELECTED,
                label: "No jar selected",
                banner: Some(messages::LABEL_BANNER_JAR_NOT_SELECTED),
            },
            Self::JarMissing => FailureFacts {
                message: messages::FAILURE_JAR_MISSING,
                label: "Jar not found",
                banner: Some(messages::LABEL_BANNER_JAR_MISSING),
            },
            Self::RateLimited => FailureFacts {
                message: messages::FAILURE_RATE_LIMITED,
                label: "Rate limited",
                banner: None,
            },
            Self::Network => FailureFacts {
                message: messages::FAILURE_NETWORK,
                label: "Network error",
                banner: None,
            },
            Self::ServerError => FailureFacts {
                message: messages::FAILURE_SERVER_ERROR,
                label: "Server error",
                banner: None,
            },
            Self::MalformedResponse => FailureFacts {
                message: messages::FAILURE_MALFORMED_RESPONSE,
                label: "Unreadable response",
                banner: None,
            },
            Self::InvalidDonation => FailureFacts {
                message: messages::FAILURE_INVALID_DONATION,
                label: "Unreadable donation",
                banner: None,
            },
            Self::Local => FailureFacts {
                message: messages::FAILURE_LOCAL,
                label: "Local error",
                banner: None,
            },
        }
    }

    pub fn message(self) -> MessageRef {
        MessageRef::new(self.facts().message)
    }

    pub fn label(self) -> &'static str {
        self.facts().label
    }

    pub fn action_banner(self) -> Option<MessageCode> {
        self.facts().banner
    }
}

impl PollError for MonobankError {
    type Failure = PollFailure;

    fn failure(&self) -> PollFailure {
        PollFailure::of(self)
    }

    fn failure_label(&self) -> &'static str {
        PollFailure::of(self).label()
    }

    fn needs_user_action(&self) -> bool {
        self.requires_user_action()
    }

    fn is_missing_token(&self) -> bool {
        matches!(self, Self::MissingToken)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use forge_platform_core::PollerPhase;

    fn board() -> StatusBoard {
        StatusBoard::new("test", Duration::ZERO, crate::health::metrics)
    }

    mod record_failure {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::missing_token(
            MonobankError::MissingToken,
            PollerPhase::AwaitingToken,
            PollFailure::MissingToken
        )]
        #[case::malformed_token(
            MonobankError::MalformedToken,
            PollerPhase::ActionRequired,
            PollFailure::TokenUnreadable
        )]
        #[case::unauthorized(
            MonobankError::Unauthorized,
            PollerPhase::ActionRequired,
            PollFailure::TokenRejected
        )]
        #[case::missing_jar(
            MonobankError::MissingJar,
            PollerPhase::ActionRequired,
            PollFailure::JarNotSelected
        )]
        #[case::invalid_jar_id(
            MonobankError::InvalidJarId,
            PollerPhase::ActionRequired,
            PollFailure::JarNotSelected
        )]
        #[case::jar_not_found(
            MonobankError::JarNotFound,
            PollerPhase::ActionRequired,
            PollFailure::JarMissing
        )]
        #[case::rate_limited(
            MonobankError::RateLimited { retry_after_secs: 60 },
            PollerPhase::Retrying,
            PollFailure::RateLimited
        )]
        #[case::server_error(
            MonobankError::Http { status: 503 },
            PollerPhase::Retrying,
            PollFailure::ServerError
        )]
        #[case::network(
            MonobankError::Network { reason: String::new() },
            PollerPhase::Retrying,
            PollFailure::Network
        )]
        #[case::malformed_response(
            MonobankError::MalformedResponse { reason: String::new() },
            PollerPhase::Retrying,
            PollFailure::MalformedResponse
        )]
        fn maps_error_to_phase_and_failure(
            #[case] error: MonobankError,
            #[case] phase: PollerPhase,
            #[case] failure: PollFailure,
        ) {
            let board = board();
            board.record_failure(&error);
            let status = board.snapshot();

            assert_eq!((status.phase, status.last_error), (phase, Some(failure)));
        }
    }

    mod uptime {
        use super::*;

        fn polled_board() -> StatusBoard {
            let board = board();
            board.record_poll(None);
            board
        }

        #[test]
        fn survives_retry() {
            let board = polled_board();
            board.record_failure(&MonobankError::Http { status: 503 });

            assert!(board.snapshot().uptime().is_some());
        }

        #[test]
        fn resets_when_user_must_act() {
            let board = polled_board();
            board.record_failure(&MonobankError::Http { status: 503 });
            board.record_failure(&MonobankError::Unauthorized);

            assert_eq!(board.snapshot().uptime(), None);
        }
    }

    mod record_rejected_donation {
        use super::*;

        #[test]
        fn records_invalid_donation_failure() {
            let board = board();
            board.record_poll(None);
            board.record_rejected_donation(&MonobankError::InvalidDonation {
                donation_id: "TX-1".to_owned(),
                reason: String::new(),
            });

            assert_eq!(
                board.snapshot().last_error,
                Some(PollFailure::InvalidDonation)
            );
        }
    }

    const ALL_FAILURES: [PollFailure; 11] = [
        PollFailure::MissingToken,
        PollFailure::TokenRejected,
        PollFailure::TokenUnreadable,
        PollFailure::JarNotSelected,
        PollFailure::JarMissing,
        PollFailure::RateLimited,
        PollFailure::Network,
        PollFailure::ServerError,
        PollFailure::MalformedResponse,
        PollFailure::InvalidDonation,
        PollFailure::Local,
    ];
    const BANNERED: [PollFailure; 5] = [
        PollFailure::MissingToken,
        PollFailure::TokenRejected,
        PollFailure::TokenUnreadable,
        PollFailure::JarNotSelected,
        PollFailure::JarMissing,
    ];

    fn distinct<T: Ord>(items: impl IntoIterator<Item = T>) -> usize {
        items
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    mod poll_failure {
        use super::*;

        #[test]
        fn messages_are_distinct() {
            assert_eq!(
                distinct(ALL_FAILURES.map(|failure| failure.facts().message)),
                ALL_FAILURES.len()
            );
        }

        #[test]
        fn labels_are_distinct() {
            assert_eq!(
                distinct(ALL_FAILURES.map(PollFailure::label)),
                ALL_FAILURES.len()
            );
        }

        #[test]
        fn labels_are_non_empty() {
            assert!(
                ALL_FAILURES
                    .iter()
                    .all(|failure| !failure.label().is_empty())
            );
        }

        #[test]
        fn banner_present_only_for_user_fixable() {
            let with_banner: Vec<PollFailure> = ALL_FAILURES
                .into_iter()
                .filter(|failure| failure.facts().banner.is_some())
                .collect();

            assert_eq!(with_banner, BANNERED);
        }

        #[test]
        fn banners_are_distinct() {
            assert_eq!(
                distinct(BANNERED.iter().filter_map(|failure| failure.facts().banner)),
                BANNERED.len()
            );
        }
    }
}
