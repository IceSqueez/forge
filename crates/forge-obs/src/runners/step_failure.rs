use forge_types::{MessageRef, SubActionOutcome};

use crate::ObsError;
use crate::vocabulary::messages;

pub(crate) fn message(error: &ObsError) -> MessageRef {
    match error {
        ObsError::Connect(detail) => messages::connect_failed_with(detail),
        ObsError::Authentication => messages::password_rejected(),
        ObsError::NotConnected | ObsError::NotStored => messages::not_connected(),
        ObsError::Storage(source) => messages::connect_failed_with(&source.to_string()),
        ObsError::Timeout => messages::request_timed_out(),
        ObsError::Protocol(detail) => messages::protocol_error(detail),
        ObsError::Payload(source) => messages::payload_invalid(&source.to_string()),
        ObsError::StudioModeInactive => messages::studio_mode_inactive(),
        ObsError::Request {
            request_type,
            message,
        } => messages::request_rejected(request_type, message),
    }
}

pub(crate) fn failed(error: &ObsError) -> SubActionOutcome {
    SubActionOutcome::Failed(message(error).into())
}

pub(crate) fn outcome<T>(result: &Result<T, ObsError>) -> SubActionOutcome {
    match result {
        Ok(_) => SubActionOutcome::Success,
        Err(error) => failed(error),
    }
}

#[cfg(test)]
mod tests {
    use forge_types::UserText;
    use rstest::rstest;

    use super::*;

    fn payload_error() -> ObsError {
        ObsError::Payload(serde_json::from_str::<serde_json::Value>("{").unwrap_err())
    }

    fn payload_detail() -> Option<String> {
        match payload_error() {
            ObsError::Payload(source) => Some(source.to_string()),
            _ => None,
        }
    }

    mod message {
        use super::*;

        #[rstest]
        #[case::connect(ObsError::Connect("refused by peer".to_owned()), "msg-obs-connect_failed", Some("refused by peer".to_owned()))]
        #[case::authentication(ObsError::Authentication, "msg-obs-password_rejected", None)]
        #[case::not_connected(ObsError::NotConnected, "msg-obs-not_connected", None)]
        #[case::timeout(ObsError::Timeout, "msg-obs-request_timed_out", None)]
        #[case::protocol(ObsError::Protocol("bad op code".to_owned()), "msg-obs-protocol_error", Some("bad op code".to_owned()))]
        #[case::payload(payload_error(), "msg-obs-payload_invalid", payload_detail())]
        #[case::studio_mode_inactive(
            ObsError::StudioModeInactive,
            "msg-obs-studio_mode_inactive",
            None
        )]
        #[case::request(
            ObsError::Request {
                request_type: "SetCurrentProgramScene".to_owned(),
                message: "ResourceNotFound".to_owned(),
            },
            "msg-obs-request_rejected",
            Some("ResourceNotFound".to_owned())
        )]
        fn maps_error_to_code_with_upstream_detail(
            #[case] error: ObsError,
            #[case] key: &str,
            #[case] detail: Option<String>,
        ) {
            let message = message(&error);

            assert_eq!(
                (
                    message.code().ftl_key(),
                    message.detail().map(|d| d.as_str().to_owned())
                ),
                (key.to_owned(), detail)
            );
        }

        #[test]
        fn names_request_type_as_argument_not_detail() {
            let error = ObsError::Request {
                request_type: "SetCurrentProgramScene".to_owned(),
                message: "ResourceNotFound".to_owned(),
            };

            let message = message(&error);

            assert_eq!(
                message.args().map(|(name, _)| name).collect::<Vec<_>>(),
                vec!["request"]
            );
            assert!(
                !message
                    .detail()
                    .unwrap()
                    .as_str()
                    .contains("SetCurrentProgramScene")
            );
        }

        #[test]
        fn carries_no_arguments_for_rejected_password() {
            assert_eq!(message(&ObsError::Authentication).args().count(), 0);
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn fails_with_catalogued_message_on_error() {
            assert!(matches!(
                outcome::<()>(&Err(ObsError::Timeout)),
                SubActionOutcome::Failed(UserText::Message(ref m))
                    if m.code().ftl_key() == "msg-obs-request_timed_out"
            ));
        }

        #[test]
        fn succeeds_on_ok() {
            assert_eq!(outcome(&Ok(())), SubActionOutcome::Success);
        }
    }
}
