use std::error::Error;
use std::io::ErrorKind;

use forge_platform_core::CredentialState;
use forge_types::MessageRef;

use crate::ObsError;
use crate::runners::step_failure;
use crate::vocabulary::messages;

impl ObsError {
    pub fn connect_failure(&self) -> MessageRef {
        match self {
            Self::Connect(detail) => messages::nothing_answered(detail),
            Self::Authentication => messages::password_rejected(),
            Self::Timeout => messages::request_timed_out(),
            Self::NotConnected => messages::connect_attempt_ended(),
            other => step_failure::message(other),
        }
    }
}

pub(crate) fn credential_state_after(failure: Option<&MessageRef>) -> CredentialState {
    if failure == Some(&messages::password_rejected()) {
        CredentialState::Rejected
    } else {
        CredentialState::Valid
    }
}

pub(crate) fn connect_failure_message(error: &obws::error::Error) -> MessageRef {
    match error {
        obws::error::Error::Timeout => messages::unreachable(),
        obws::error::Error::Handshake(obws::client::HandshakeError::NoIdentified) => {
            messages::password_rejected()
        }
        obws::error::Error::Handshake(obws::client::HandshakeError::ConnectionClosed(Some(
            details,
        ))) if u16::from(details.code)
            == u16::from(obws::responses::WebSocketCloseCode::AuthenticationFailed) =>
        {
            messages::password_rejected()
        }
        obws::error::Error::Connect(_) => match io_error_kind(error) {
            Some(ErrorKind::ConnectionRefused) => messages::connect_refused(),
            Some(_) => messages::unreachable(),
            None => messages::connect_failed(),
        },
        _ => messages::connect_failed(),
    }
}

fn io_error_kind(error: &(dyn Error + 'static)) -> Option<ErrorKind> {
    let mut current = error.source();
    while let Some(source) = current {
        if let Some(io_error) = source.downcast_ref::<std::io::Error>() {
            return Some(io_error.kind());
        }
        current = source.source();
    }
    None
}

#[cfg(test)]
mod tests {
    use obws::client::HandshakeError;
    use obws::error::Error;
    use rstest::rstest;

    use forge_platform_core::CredentialState;
    use forge_types::MessageRef;

    use super::{connect_failure_message, credential_state_after};
    use crate::ObsError;
    use crate::vocabulary::messages;

    #[rstest]
    #[case::no_failure(None, CredentialState::Valid)]
    #[case::unreachable(Some(messages::unreachable()), CredentialState::Valid)]
    #[case::connection_lost(Some(messages::connection_lost()), CredentialState::Valid)]
    #[case::password_rejected(Some(messages::password_rejected()), CredentialState::Rejected)]
    fn credential_state_after_rejects_only_refused_password(
        #[case] failure: Option<MessageRef>,
        #[case] expected: CredentialState,
    ) {
        assert_eq!(credential_state_after(failure.as_ref()), expected);
    }

    #[rstest]
    #[case::connect_timeout(Error::Timeout, "unreachable")]
    #[case::no_identified(Error::Handshake(HandshakeError::NoIdentified), "password_rejected")]
    #[case::closed_without_details(
        Error::Handshake(HandshakeError::ConnectionClosed(None)),
        "connect_failed"
    )]
    #[case::no_hello(Error::Handshake(HandshakeError::NoHello), "connect_failed")]
    fn connect_failure_message_maps_causeless_error_to_code(
        #[case] error: Error,
        #[case] expected: &str,
    ) {
        assert_eq!(connect_failure_message(&error).code().name(), expected);
    }

    mod connect_failure {
        use super::*;

        #[rstest]
        #[case::connect(ObsError::Connect("refused".to_owned()), "msg-obs-nothing_answered")]
        #[case::authentication(ObsError::Authentication, "msg-obs-password_rejected")]
        #[case::timeout(ObsError::Timeout, "msg-obs-request_timed_out")]
        #[case::not_connected(ObsError::NotConnected, "msg-obs-connect_attempt_ended")]
        #[case::not_stored(ObsError::NotStored, "msg-obs-not_connected")]
        #[case::protocol(ObsError::Protocol("bad op code".to_owned()), "msg-obs-protocol_error")]
        fn reads_as_own_connect_text(#[case] error: ObsError, #[case] expected: &str) {
            assert_eq!(error.connect_failure().code().ftl_key(), expected);
        }

        #[test]
        fn keeps_transport_detail() {
            const TRANSPORT_DETAIL: &str = "tcp connect to 192.0.2.1:4455 failed";

            let failure = ObsError::Connect(TRANSPORT_DETAIL.to_owned()).connect_failure();

            assert_eq!(
                failure.detail().map(|detail| detail.as_str()),
                Some(TRANSPORT_DETAIL)
            );
        }
    }
}
