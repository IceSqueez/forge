use forge_types::{MessageRef, SubActionOutcome};

use crate::error::MidiError;
use crate::vocabulary::messages;

pub(crate) fn message(error: &MidiError) -> MessageRef {
    match error {
        MidiError::PortNotFound { name } => messages::port_not_found(name),
        MidiError::InvalidStatusByte(byte) => messages::invalid_status_byte(*byte),
        MidiError::ValueOutOfRange { value, max } => messages::value_out_of_range(*value, *max),
        MidiError::MidirInit(detail) => messages::backend_unavailable_with(detail),
        MidiError::MidirConnect(detail) => messages::port_connect_failed(detail),
        MidiError::OutputSend(detail) => messages::send_failed(detail),
        MidiError::SupervisorUnavailable => messages::supervisor_unavailable(),
    }
}

pub(crate) fn outcome(result: &Result<(), MidiError>) -> SubActionOutcome {
    match result {
        Ok(()) => SubActionOutcome::Success,
        Err(error) => SubActionOutcome::Failed(message(error).into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use forge_types::{MessageArg, UserText, VerbatimText};
    use rstest::rstest;

    mod message {
        use super::*;

        #[rstest]
        #[case::port_not_found(MidiError::PortNotFound { name: "Pad".into() }, "midi.port_not_found")]
        #[case::invalid_status_byte(MidiError::InvalidStatusByte(0x7F), "midi.invalid_status_byte")]
        #[case::value_out_of_range(MidiError::ValueOutOfRange { value: 200, max: 127 }, "midi.value_out_of_range")]
        #[case::midir_init(MidiError::MidirInit("alsa down".into()), "midi.backend_unavailable")]
        #[case::midir_connect(MidiError::MidirConnect("busy".into()), "midi.port_connect_failed")]
        #[case::output_send(MidiError::OutputSend("pipe".into()), "midi.send_failed")]
        #[case::supervisor_unavailable(
            MidiError::SupervisorUnavailable,
            "midi.supervisor_unavailable"
        )]
        fn maps_error_to_code(#[case] error: MidiError, #[case] expected: &str) {
            assert_eq!(super::super::message(&error).code().to_string(), expected);
        }

        #[test]
        fn port_not_found_carries_verbatim_port_name() {
            let error = MidiError::PortNotFound { name: "Pad".into() };
            assert_eq!(
                super::super::message(&error).arg("port"),
                Some(&MessageArg::Verbatim(VerbatimText::new("Pad")))
            );
        }

        #[test]
        fn invalid_status_carries_numeric_byte() {
            assert_eq!(
                super::super::message(&MidiError::InvalidStatusByte(0x7F)).arg("byte"),
                Some(&MessageArg::Int(0x7F))
            );
        }

        #[test]
        fn out_of_range_carries_value_with_maximum() {
            let mapped = super::super::message(&MidiError::ValueOutOfRange {
                value: 200,
                max: 127,
            });

            assert_eq!(
                (mapped.arg("value"), mapped.arg("max")),
                (Some(&MessageArg::Int(200)), Some(&MessageArg::Int(127)))
            );
        }

        #[test]
        fn backend_init_keeps_upstream_text_as_detail() {
            let mapped = super::super::message(&MidiError::MidirInit("alsa down".into()));
            assert_eq!(mapped.detail().map(|d| d.as_str()), Some("alsa down"));
        }

        #[test]
        fn omits_detail_when_no_upstream_text() {
            assert!(
                super::super::message(&MidiError::SupervisorUnavailable)
                    .detail()
                    .is_none()
            );
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn reports_success_for_sent_message() {
            assert!(matches!(
                super::super::outcome(&Ok(())),
                SubActionOutcome::Success
            ));
        }

        #[test]
        fn carries_mapped_message_for_failed_send() {
            assert_eq!(
                super::super::outcome(&Err(MidiError::SupervisorUnavailable)),
                SubActionOutcome::Failed(UserText::Message(super::super::message(
                    &MidiError::SupervisorUnavailable
                )))
            );
        }
    }
}
