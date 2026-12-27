use forge_platform_core::PlatformError;
use forge_types::{MessageRef, SubActionOutcome, UserText};

use crate::vocabulary::messages;

pub(crate) fn platform_message(error: &PlatformError) -> MessageRef {
    match error {
        PlatformError::RateLimited { retry_after } => messages::rate_limited(*retry_after),
        PlatformError::RateLimitExhausted | PlatformError::QuotaExhausted => {
            messages::rate_budget_exhausted()
        }
        PlatformError::ReauthRequired { .. } => messages::reauth_required(),
        PlatformError::Auth { reason } => messages::auth_refused(reason),
        PlatformError::DeviceAuthEnded(_) => messages::auth_refused(&error.to_string()),
        PlatformError::Http { status, .. } => messages::request_refused(*status),
        PlatformError::Refused { reason } => messages::request_failed(reason),
        PlatformError::MalformedResponse { reason } => messages::response_unreadable(reason),
        PlatformError::Serialization(error) => messages::response_unreadable(&error.to_string()),
        PlatformError::Network { reason } => messages::request_failed(reason),
        PlatformError::Io(_)
        | PlatformError::Storage { .. }
        | PlatformError::Internal { .. }
        | PlatformError::UnknownSender { .. }
        | PlatformError::LoopbackPortInUse { .. }
        | PlatformError::Unsupported { .. }
        | PlatformError::EndpointOverrideRefused { .. } => {
            messages::request_failed(&error.to_string())
        }
    }
}

pub(crate) fn failed(error: &PlatformError) -> UserText {
    platform_message(error).into()
}

pub(crate) fn outcome<T>(result: &Result<T, PlatformError>) -> SubActionOutcome {
    match result {
        Ok(_) => SubActionOutcome::Success,
        Err(error) => SubActionOutcome::Failed(failed(error)),
    }
}

pub(crate) fn token_failed(error: &PlatformError) -> UserText {
    match error {
        PlatformError::ReauthRequired { .. } => messages::reauth_required().into(),
        other => messages::token_unavailable(&other.to_string()).into(),
    }
}

pub(crate) fn broadcaster_failed(error: &PlatformError) -> UserText {
    match error {
        PlatformError::ReauthRequired { .. } => messages::reauth_required().into(),
        other => messages::broadcaster_unavailable(&other.to_string()).into(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_types::MessageArg;
    use rstest::rstest;

    use super::*;

    const UPSTREAM: &str = "upstream-secret-text";

    fn message(text: &UserText) -> &MessageRef {
        match text {
            UserText::Message(message) => message,
            UserText::Verbatim(text) => panic!("expected a coded message, got {text:?}"),
        }
    }

    fn io_error() -> PlatformError {
        PlatformError::Io(std::io::Error::other(UPSTREAM))
    }

    fn serialization_error() -> PlatformError {
        PlatformError::Serialization(serde_json::from_str::<u8>(UPSTREAM).unwrap_err())
    }

    fn upstream_network() -> PlatformError {
        PlatformError::Network {
            reason: UPSTREAM.into(),
        }
    }

    mod failed {
        use super::*;

        #[rstest]
        #[case::rate_limited(
            PlatformError::RateLimited { retry_after: Duration::from_secs(7) },
            "kick.rate_limited"
        )]
        #[case::client_budget(PlatformError::RateLimitExhausted, "kick.rate_budget_exhausted")]
        #[case::daily_quota(PlatformError::QuotaExhausted, "kick.rate_budget_exhausted")]
        #[case::reauth(
            PlatformError::ReauthRequired { platform: "kick".into() },
            "kick.reauth_required"
        )]
        #[case::auth(PlatformError::Auth { reason: UPSTREAM.into() }, "kick.auth_refused")]
        #[case::device_sign_in_ended(
            PlatformError::DeviceAuthEnded(forge_platform_core::DeviceAuthEnd::Expired),
            "kick.auth_refused"
        )]
        #[case::http(
            PlatformError::Http { status: 403, body: UPSTREAM.into() },
            "kick.request_refused"
        )]
        #[case::malformed(
            PlatformError::MalformedResponse { reason: UPSTREAM.into() },
            "kick.response_unreadable"
        )]
        #[case::serialization(serialization_error(), "kick.response_unreadable")]
        #[case::network(upstream_network(), "kick.request_failed")]
        #[case::refused(PlatformError::Refused { reason: UPSTREAM.into() }, "kick.request_failed")]
        #[case::io(io_error(), "kick.request_failed")]
        #[case::loopback(PlatformError::LoopbackPortInUse { port: 1 }, "kick.request_failed")]
        #[case::unsupported(
            PlatformError::Unsupported { feature: "f".into() },
            "kick.request_failed"
        )]
        #[case::endpoint_override(
            PlatformError::EndpointOverrideRefused {
                variable: "V",
                reason: forge_platform_core::EndpointRefusal::NotLoopback,
            },
            "kick.request_failed"
        )]
        fn maps_error_to_code(#[case] error: PlatformError, #[case] code: &str) {
            assert_eq!(failed(&error).code_or_text(), code);
        }

        #[rstest]
        #[case::auth(PlatformError::Auth { reason: UPSTREAM.into() })]
        #[case::malformed(PlatformError::MalformedResponse { reason: UPSTREAM.into() })]
        #[case::network(upstream_network())]
        #[case::refused(PlatformError::Refused { reason: UPSTREAM.into() })]
        #[case::io(io_error())]
        fn carries_upstream_text_only_as_detail(#[case] error: PlatformError) {
            let text = failed(&error);
            let message = message(&text);

            assert_eq!(
                (
                    message
                        .detail()
                        .is_some_and(|d| d.as_str().contains(UPSTREAM)),
                    message
                        .args()
                        .any(|(_, v)| format!("{v:?}").contains(UPSTREAM)),
                    message.code().to_string().contains(UPSTREAM),
                ),
                (true, false, false)
            );
        }

        #[test]
        fn drops_http_body() {
            let text = failed(&PlatformError::Http {
                status: 500,
                body: UPSTREAM.into(),
            });
            let message = message(&text);

            assert!(message.detail().is_none());
            assert!(
                message
                    .args()
                    .all(|(_, v)| !format!("{v:?}").contains(UPSTREAM))
            );
        }

        #[test]
        fn carries_http_status_as_integer() {
            let text = failed(&PlatformError::Http {
                status: 429,
                body: String::new(),
            });

            assert_eq!(message(&text).arg("status"), Some(&MessageArg::Int(429)));
        }

        #[test]
        fn carries_retry_delay_without_detail() {
            let text = failed(&PlatformError::RateLimited {
                retry_after: Duration::from_secs(42),
            });

            assert_eq!(
                (
                    message(&text).arg("seconds"),
                    message(&text).detail().is_none()
                ),
                (Some(&MessageArg::Int(42)), true)
            );
        }

        #[test]
        fn reauth_carries_no_detail_or_args() {
            let text = failed(&PlatformError::ReauthRequired {
                platform: UPSTREAM.into(),
            });
            let message = message(&text);

            assert_eq!(
                (message.detail().is_none(), message.args().count()),
                (true, 0)
            );
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn is_success_for_ok() {
            assert_eq!(outcome(&Ok::<(), _>(())), SubActionOutcome::Success);
        }

        #[test]
        fn is_coded_failure_for_err() {
            assert!(matches!(
                outcome(&Err::<(), _>(PlatformError::RateLimitExhausted)),
                SubActionOutcome::Failed(reason)
                    if reason.code_or_text() == "kick.rate_budget_exhausted"
            ));
        }
    }

    mod lookup_failure {
        use super::*;

        type Lookup = fn(&PlatformError) -> UserText;

        #[rstest]
        #[case::token(token_failed as Lookup, "kick.token_unavailable")]
        #[case::broadcaster(broadcaster_failed as Lookup, "kick.broadcaster_unavailable")]
        fn uses_own_code(#[case] lookup: Lookup, #[case] code: &str) {
            assert_eq!(lookup(&upstream_network()).code_or_text(), code);
        }

        #[rstest]
        #[case::token(token_failed as Lookup)]
        #[case::broadcaster(broadcaster_failed as Lookup)]
        fn carries_cause_only_as_detail(#[case] lookup: Lookup) {
            let text = lookup(&upstream_network());

            assert_eq!(
                (
                    message(&text)
                        .detail()
                        .is_some_and(|d| d.as_str().contains(UPSTREAM)),
                    message(&text).args().count()
                ),
                (true, 0)
            );
        }

        #[rstest]
        #[case::token(token_failed as Lookup)]
        #[case::broadcaster(broadcaster_failed as Lookup)]
        fn asks_for_sign_in_on_reauth(#[case] lookup: Lookup) {
            let reauth = PlatformError::ReauthRequired {
                platform: "kick".into(),
            };

            assert_eq!(lookup(&reauth).code_or_text(), "kick.reauth_required");
        }
    }
}
