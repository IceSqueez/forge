use crate::error::MidiError;
use crate::events::{MidiEvent, MidiOutMessage};
use crate::vocabulary::limits::{CHANNEL_MAX, DATA_BYTE_MAX};

pub(crate) const NOTE_ON_STATUS: u8 = 0x90;
const NOTE_OFF_STATUS: u8 = 0x80;
const CONTROL_CHANGE_STATUS: u8 = 0xB0;

pub(crate) fn decode_midi_bytes(data: &[u8]) -> Result<Option<MidiEvent>, MidiError> {
    if data.is_empty() {
        return Ok(None);
    }
    let status = data[0];
    if status & 0x80 == 0 {
        return Err(MidiError::InvalidStatusByte(status));
    }
    let msg_type = status & 0xF0;
    let channel = status & 0x0F;
    match msg_type {
        0x80 => {
            if data.len() < 3 {
                return Ok(None);
            }
            Ok(Some(MidiEvent::NoteOff {
                note: data[1],
                velocity: data[2],
                channel,
            }))
        }
        NOTE_ON_STATUS => {
            if data.len() < 3 {
                return Ok(None);
            }
            if data[2] == 0 {
                Ok(Some(MidiEvent::NoteOff {
                    note: data[1],
                    velocity: 0,
                    channel,
                }))
            } else {
                Ok(Some(MidiEvent::NoteOn {
                    note: data[1],
                    velocity: data[2],
                    channel,
                }))
            }
        }
        0xB0 => {
            if data.len() < 3 {
                return Ok(None);
            }
            Ok(Some(MidiEvent::ControlChange {
                controller: data[1],
                value: data[2],
                channel,
            }))
        }
        0xC0 => {
            if data.len() < 2 {
                return Ok(None);
            }
            Ok(Some(MidiEvent::ProgramChange {
                program: data[1],
                channel,
            }))
        }
        0xE0 => {
            if data.len() < 3 {
                return Ok(None);
            }
            let value = (u16::from(data[2]) << 7) | u16::from(data[1]);
            Ok(Some(MidiEvent::PitchBend { value, channel }))
        }
        _ => Ok(None),
    }
}

fn in_range(value: u8, max: i64) -> Result<u8, MidiError> {
    if i64::from(value) <= max {
        Ok(value)
    } else {
        Err(MidiError::ValueOutOfRange { value, max })
    }
}

fn channel_message(status: u8, channel: u8, first: u8, second: u8) -> Result<Vec<u8>, MidiError> {
    Ok(vec![
        status | in_range(channel, CHANNEL_MAX)?,
        in_range(first, DATA_BYTE_MAX)?,
        in_range(second, DATA_BYTE_MAX)?,
    ])
}

pub(crate) fn message_to_bytes(message: &MidiOutMessage) -> Result<Vec<u8>, MidiError> {
    match message {
        MidiOutMessage::NoteOn {
            note,
            velocity,
            channel,
        } => channel_message(NOTE_ON_STATUS, *channel, *note, *velocity),
        MidiOutMessage::NoteOff {
            note,
            velocity,
            channel,
        } => channel_message(NOTE_OFF_STATUS, *channel, *note, *velocity),
        MidiOutMessage::ControlChange {
            controller,
            value,
            channel,
        } => channel_message(CONTROL_CHANGE_STATUS, *channel, *controller, *value),
        MidiOutMessage::Raw(bytes) => {
            if bytes.is_empty() || (bytes[0] & 0x80 == 0) {
                Err(MidiError::InvalidStatusByte(
                    bytes.first().copied().unwrap_or(0),
                ))
            } else {
                Ok(bytes.clone())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod decode {
        use super::*;

        #[rstest]
        #[case::note_on(&[0x90, 60, 127], MidiEvent::NoteOn { note: 60, velocity: 127, channel: 0 })]
        #[case::note_on_top_channel(&[0x9F, 64, 80], MidiEvent::NoteOn { note: 64, velocity: 80, channel: 15 })]
        #[case::note_on_zero_velocity_as_note_off(&[0x90, 60, 0], MidiEvent::NoteOff { note: 60, velocity: 0, channel: 0 })]
        #[case::note_off(&[0x80, 48, 64], MidiEvent::NoteOff { note: 48, velocity: 64, channel: 0 })]
        #[case::control_change_channel_one(&[0xB1, 7, 100], MidiEvent::ControlChange { controller: 7, value: 100, channel: 1 })]
        #[case::control_change_channel_two(&[0xB2, 11, 64], MidiEvent::ControlChange { controller: 11, value: 64, channel: 2 })]
        #[case::pitch_bend_full_down(&[0xE0, 0x00, 0x00], MidiEvent::PitchBend { value: 0, channel: 0 })]
        #[case::pitch_bend_center(&[0xE0, 0x00, 0x40], MidiEvent::PitchBend { value: 8192, channel: 0 })]
        #[case::pitch_bend_full_up(&[0xE0, 0x7F, 0x7F], MidiEvent::PitchBend { value: 16383, channel: 0 })]
        #[case::pitch_bend_channel(&[0xE5, 0x00, 0x40], MidiEvent::PitchBend { value: 8192, channel: 5 })]
        #[case::program_change(&[0xC0, 10], MidiEvent::ProgramChange { program: 10, channel: 0 })]
        #[case::program_change_channel(&[0xC3, 10], MidiEvent::ProgramChange { program: 10, channel: 3 })]
        fn returns_event_for_status_byte(#[case] bytes: &[u8], #[case] expected: MidiEvent) {
            assert_eq!(decode_midi_bytes(bytes).unwrap(), Some(expected));
        }

        #[rstest]
        #[case::channel_pressure(&[0xD0, 64])]
        #[case::truncated_pitch_bend(&[0xE0, 0x00])]
        #[case::truncated_program_change(&[0xC0])]
        #[case::empty(&[])]
        fn returns_none_for_unsupported_message(#[case] bytes: &[u8]) {
            assert_eq!(decode_midi_bytes(bytes).unwrap(), None);
        }

        #[test]
        fn returns_error_when_status_lacks_high_bit() {
            let result = decode_midi_bytes(&[0x40, 60, 127]);
            assert!(matches!(result, Err(MidiError::InvalidStatusByte(0x40))));
        }
    }

    mod encode {
        use super::*;

        #[derive(Clone, Copy)]
        enum ChannelKind {
            NoteOn,
            NoteOff,
            ControlChange,
        }

        fn channel_message(
            kind: ChannelKind,
            channel: u8,
            first: u8,
            second: u8,
        ) -> MidiOutMessage {
            match kind {
                ChannelKind::NoteOn => MidiOutMessage::NoteOn {
                    note: first,
                    velocity: second,
                    channel,
                },
                ChannelKind::NoteOff => MidiOutMessage::NoteOff {
                    note: first,
                    velocity: second,
                    channel,
                },
                ChannelKind::ControlChange => MidiOutMessage::ControlChange {
                    controller: first,
                    value: second,
                    channel,
                },
            }
        }

        #[rstest]
        #[case::note_on(MidiOutMessage::NoteOn { note: 72, velocity: 64, channel: 0 }, vec![0x90, 72, 64])]
        #[case::note_off(MidiOutMessage::NoteOff { note: 48, velocity: 0, channel: 1 }, vec![0x81, 48, 0])]
        #[case::control_change(MidiOutMessage::ControlChange { controller: 7, value: 127, channel: 3 }, vec![0xB3, 7, 127])]
        #[case::raw(MidiOutMessage::Raw(vec![0x90, 60, 100]), vec![0x90, 60, 100])]
        fn writes_wire_bytes(#[case] message: MidiOutMessage, #[case] expected: Vec<u8>) {
            assert_eq!(message_to_bytes(&message).unwrap(), expected);
        }

        #[rstest]
        #[case::note_on(ChannelKind::NoteOn, 0x9F)]
        #[case::note_off(ChannelKind::NoteOff, 0x8F)]
        #[case::control_change(ChannelKind::ControlChange, 0xBF)]
        fn accepts_top_of_every_range(#[case] kind: ChannelKind, #[case] status: u8) {
            let message = channel_message(kind, 15, 127, 127);
            assert_eq!(message_to_bytes(&message).unwrap(), vec![status, 127, 127]);
        }

        #[rstest]
        #[case::channel_sixteen(16, 127, 127, 16, 15)]
        #[case::first_data_byte_128(15, 128, 127, 128, 127)]
        #[case::second_data_byte_128(15, 127, 128, 128, 127)]
        #[case::every_byte_255(255, 255, 255, 255, 15)]
        fn refuses_one_past_range(
            #[values(ChannelKind::NoteOn, ChannelKind::NoteOff, ChannelKind::ControlChange)]
            kind: ChannelKind,
            #[case] channel: u8,
            #[case] first: u8,
            #[case] second: u8,
            #[case] refused: u8,
            #[case] max: i64,
        ) {
            let error =
                message_to_bytes(&channel_message(kind, channel, first, second)).unwrap_err();
            assert!(matches!(
                error,
                MidiError::ValueOutOfRange { value, max: limit } if value == refused && limit == max
            ));
        }

        #[rstest]
        #[case::data_byte_first(vec![0x00], 0x00)]
        #[case::empty(vec![], 0)]
        fn raw_returns_invalid_status(#[case] bytes: Vec<u8>, #[case] reported: u8) {
            assert!(matches!(
                message_to_bytes(&MidiOutMessage::Raw(bytes)),
                Err(MidiError::InvalidStatusByte(byte)) if byte == reported
            ));
        }
    }
}
