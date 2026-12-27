use forge_types::SubActionOutcome;

use crate::error::VTubeError;

pub(crate) fn failed(error: &VTubeError) -> SubActionOutcome {
    SubActionOutcome::Failed(error.user_message().into())
}

pub(crate) fn outcome<T>(result: &Result<T, VTubeError>) -> SubActionOutcome {
    match result {
        Ok(_) => SubActionOutcome::Success,
        Err(error) => failed(error),
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{MessageArg, MessageRef, UserText};
    use rstest::rstest;

    use super::*;
    use crate::vocabulary::messages;

    fn json_error() -> serde_json::Error {
        serde_json::from_str::<serde_json::Value>("{").unwrap_err()
    }

    fn rejected() -> VTubeError {
        VTubeError::Rejected {
            error_id: 50,
            message: "Hotkey not found".to_owned(),
        }
    }

    mod user_message {
        use super::*;

        #[rstest]
        #[case::connect(
            VTubeError::Connect {
                message: messages::connect_failed(),
                detail: "refused by peer".to_owned(),
            },
            "msg-vtube-connect_failed",
            Some("refused by peer".to_owned())
        )]
        #[case::api_disabled(VTubeError::ApiDisabled, "msg-vtube-api_disabled", None)]
        #[case::token_denied(VTubeError::TokenDenied, "msg-vtube-access_denied", None)]
        #[case::token_timeout(VTubeError::TokenTimeout, "msg-vtube-approval_timeout", None)]
        #[case::token_rejected(VTubeError::TokenRejected, "msg-vtube-token_rejected", None)]
        #[case::request(
            VTubeError::Request { message: "socket reset".to_owned() },
            "msg-vtube-request_failed",
            Some("socket reset".to_owned())
        )]
        #[case::rejected(rejected(), "msg-vtube-request_rejected", Some("Hotkey not found".to_owned()))]
        #[case::not_connected(VTubeError::NotConnected, "msg-vtube-not_connected", None)]
        #[case::timeout(VTubeError::Timeout, "msg-vtube-request_timed_out", None)]
        #[case::json(
            VTubeError::Json(json_error()),
            "msg-vtube-payload_invalid",
            Some(json_error().to_string())
        )]
        #[case::credentials(
            VTubeError::Credentials(forge_storage::StorageError::Decryption),
            "msg-vtube-request_failed",
            Some("decryption failed".to_owned())
        )]
        fn maps_error_to_code_with_upstream_detail(
            #[case] error: VTubeError,
            #[case] expected_key: &str,
            #[case] expected_detail: Option<String>,
        ) {
            let mapped = error.user_message();

            assert_eq!(
                (
                    mapped.code().ftl_key(),
                    mapped.detail().map(|d| d.as_str().to_owned())
                ),
                (expected_key.to_owned(), expected_detail)
            );
        }

        #[test]
        fn carries_rejected_error_id_as_only_argument() {
            let mapped = rejected().user_message();

            assert_eq!(
                mapped.args().collect::<Vec<_>>(),
                vec![("error_id", &MessageArg::Int(50))]
            );
        }

        #[test]
        fn keeps_rejected_error_id_out_of_detail() {
            let mapped = rejected().user_message();

            assert!(!mapped.detail().unwrap().as_str().contains("50"));
        }

        #[rstest]
        #[case::api_disabled(VTubeError::ApiDisabled)]
        #[case::token_denied(VTubeError::TokenDenied)]
        #[case::token_timeout(VTubeError::TokenTimeout)]
        #[case::token_rejected(VTubeError::TokenRejected)]
        #[case::not_connected(VTubeError::NotConnected)]
        #[case::timeout(VTubeError::Timeout)]
        fn carries_no_arguments_without_upstream_text(#[case] error: VTubeError) {
            assert_eq!(error.user_message().args().count(), 0);
        }

        #[rstest]
        #[case::refused(messages::connect_refused())]
        #[case::unreachable(messages::unreachable())]
        #[case::lost(messages::connection_lost())]
        fn keeps_connect_dial_text(#[case] dial_text: MessageRef) {
            let error = VTubeError::Connect {
                message: dial_text.clone(),
                detail: "io error".to_owned(),
            };

            assert_eq!(error.user_message().code(), dial_text.code());
        }

        mod transport_detail {
            use super::*;

            const TRANSPORT_DETAIL: &str = "tcp connect to 192.0.2.1:8001 failed";

            fn mapped() -> MessageRef {
                VTubeError::Connect {
                    message: messages::unreachable(),
                    detail: format!(" {TRANSPORT_DETAIL} "),
                }
                .user_message()
            }

            #[test]
            fn is_kept_trimmed() {
                assert_eq!(
                    mapped().detail().map(|detail| detail.as_str()),
                    Some(TRANSPORT_DETAIL)
                );
            }

            #[test]
            fn is_left_out_of_debug_output() {
                assert!(!format!("{:?}", mapped()).contains(TRANSPORT_DETAIL));
            }
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn fails_with_catalogued_code_on_error() {
            assert!(matches!(
                outcome::<()>(&Err(VTubeError::Timeout)),
                SubActionOutcome::Failed(UserText::Message(ref m))
                    if m.code().ftl_key() == "msg-vtube-request_timed_out"
            ));
        }

        #[test]
        fn succeeds_on_ok() {
            assert_eq!(outcome(&Ok(())), SubActionOutcome::Success);
        }
    }
}
