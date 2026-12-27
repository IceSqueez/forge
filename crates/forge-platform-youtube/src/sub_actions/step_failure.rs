use forge_platform_core::PlatformError;
use forge_types::{MessageRef, SubActionOutcome, UserText};

use crate::api::google_error;
use crate::vocabulary::messages;

pub(super) fn platform_message(error: &PlatformError) -> MessageRef {
    match error {
        PlatformError::RateLimited { retry_after } => messages::rate_limited(*retry_after),
        PlatformError::RateLimitExhausted => messages::rate_budget_exhausted(),
        PlatformError::QuotaExhausted => messages::quota_exhausted(),
        PlatformError::ReauthRequired { .. } => messages::reauth_required(),
        PlatformError::Auth { reason } => messages::auth_refused(reason),
        PlatformError::DeviceAuthEnded(_) => messages::auth_refused(&error.to_string()),
        PlatformError::Http { status, body } => {
            messages::request_refused(*status, google_error::summary(body).as_deref())
        }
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

pub(super) fn failed(error: &PlatformError) -> UserText {
    platform_message(error).into()
}

pub(super) fn outcome<T>(result: &Result<T, PlatformError>) -> SubActionOutcome {
    match result {
        Ok(_) => SubActionOutcome::Success,
        Err(error) => SubActionOutcome::Failed(failed(error)),
    }
}
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_platform_core::EndpointRefusal;
    use forge_types::MessageArg;
    use rstest::rstest;

    use super::*;

    const UPSTREAM_TEXT: &str = "upstream-sentinel-text";

    fn code(message: &MessageRef) -> String {
        message.code().to_string()
    }

    fn detail(message: &MessageRef) -> Option<&str> {
        message.detail().map(|d| d.as_str())
    }

    mod platform_message {
        use super::*;

        #[rstest]
        #[case::rate_limited(
            PlatformError::RateLimited { retry_after: Duration::from_secs(12) },
            "youtube.rate_limited",
            Some(MessageArg::Int(12)),
            false
        )]
        #[case::rate_budget_exhausted(
            PlatformError::RateLimitExhausted,
            "youtube.rate_budget_exhausted",
            None,
            false
        )]
        #[case::quota_exhausted(
            PlatformError::QuotaExhausted,
            "youtube.quota_exhausted",
            None,
            false
        )]
        #[case::reauth_required(
            PlatformError::ReauthRequired { platform: UPSTREAM_TEXT.into() },
            "youtube.reauth_required",
            None,
            false
        )]
        #[case::auth_refused(
            PlatformError::Auth { reason: UPSTREAM_TEXT.into() },
            "youtube.auth_refused",
            None,
            true
        )]
        #[case::device_auth_denied(
            PlatformError::DeviceAuthEnded(forge_platform_core::DeviceAuthEnd::Denied),
            "youtube.auth_refused",
            None,
            true
        )]
        #[case::http_refused(
            PlatformError::Http { status: 503, body: UPSTREAM_TEXT.into() },
            "youtube.request_refused",
            Some(MessageArg::Int(503)),
            false
        )]
        #[case::refused(
            PlatformError::Refused { reason: UPSTREAM_TEXT.into() },
            "youtube.request_failed",
            None,
            true
        )]
        #[case::malformed_response(
            PlatformError::MalformedResponse { reason: UPSTREAM_TEXT.into() },
            "youtube.response_unreadable",
            None,
            true
        )]
        #[case::serialization(
            PlatformError::Serialization(
                serde_json::from_str::<serde_json::Value>("{").unwrap_err()
            ),
            "youtube.response_unreadable",
            None,
            true
        )]
        #[case::network(
            PlatformError::Network { reason: UPSTREAM_TEXT.into() },
            "youtube.request_failed",
            None,
            true
        )]
        #[case::io(
            PlatformError::Io(std::io::Error::other(UPSTREAM_TEXT)),
            "youtube.request_failed",
            None,
            true
        )]
        #[case::loopback_port_in_use(
            PlatformError::LoopbackPortInUse { port: 8080 },
            "youtube.request_failed",
            None,
            true
        )]
        #[case::unsupported(
            PlatformError::Unsupported { feature: "x".into() },
            "youtube.request_failed",
            None,
            true
        )]
        #[case::endpoint_override_refused(
            PlatformError::EndpointOverrideRefused {
                variable: "V",
                reason: EndpointRefusal::Malformed,
            },
            "youtube.request_failed",
            None,
            true
        )]
        fn maps_error_to_code_args_and_detail(
            #[case] error: PlatformError,
            #[case] expected_code: &str,
            #[case] first_arg: Option<MessageArg>,
            #[case] has_detail: bool,
        ) {
            let message = platform_message(&error);

            assert_eq!(
                (
                    code(&message),
                    message.args().next().map(|(_, v)| v.clone()),
                    detail(&message).is_some(),
                ),
                (expected_code.to_owned(), first_arg, has_detail)
            );
        }

        #[test]
        fn uses_google_error_summary_as_detail_when_body_is_google_error() {
            let message = platform_message(&PlatformError::Http {
                status: 400,
                body: r#"{"error":{"code":400,"message":"Precondition check failed.","errors":[{"message":"Precondition check failed.","domain":"youtube.api.v3.LiveChatModeratorInsertResponse.Error","reason":"INSERT_FAILED"}],"status":"FAILED_PRECONDITION"}}"#.into(),
            });

            assert_eq!(
                (
                    code(&message),
                    message.arg("status").cloned(),
                    detail(&message)
                ),
                (
                    "youtube.request_refused".to_owned(),
                    Some(MessageArg::Int(400)),
                    Some("Precondition check failed. - INSERT_FAILED")
                )
            );
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn is_success_when_ok() {
            assert_eq!(outcome(&Ok(())), SubActionOutcome::Success);
        }

        #[test]
        fn carries_mapped_message_when_err() {
            assert_eq!(
                outcome::<()>(&Err(PlatformError::QuotaExhausted)),
                SubActionOutcome::Failed(failed(&PlatformError::QuotaExhausted))
            );
        }
    }
}
