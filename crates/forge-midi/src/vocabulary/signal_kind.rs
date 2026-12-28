use serde::{Deserialize, Serialize};

use super::event_kinds;
use super::fields::input as fields;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidiSignalKind {
    NoteOn,
    NoteOff,
    ControlChange,
    PitchBend,
    ProgramChange,
}

impl MidiSignalKind {
    pub const fn event_kind(self) -> &'static str {
        match self {
            Self::NoteOn => event_kinds::NOTE_ON,
            Self::NoteOff => event_kinds::NOTE_OFF,
            Self::ControlChange => event_kinds::CONTROL_CHANGE,
            Self::PitchBend => event_kinds::PITCH_BEND,
            Self::ProgramChange => event_kinds::PROGRAM_CHANGE,
        }
    }

    pub(crate) const fn number_field(self) -> Option<&'static str> {
        match self {
            Self::NoteOn | Self::NoteOff => Some(fields::NOTE),
            Self::ControlChange => Some(fields::CONTROLLER),
            Self::ProgramChange => Some(fields::PROGRAM),
            Self::PitchBend => None,
        }
    }

    pub(crate) const fn value_field(self) -> Option<&'static str> {
        match self {
            Self::NoteOn | Self::NoteOff => Some(fields::VELOCITY),
            Self::ControlChange | Self::PitchBend => Some(fields::VALUE),
            Self::ProgramChange => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [(MidiSignalKind, &str); 5] = [
        (MidiSignalKind::NoteOn, "note_on"),
        (MidiSignalKind::NoteOff, "note_off"),
        (MidiSignalKind::ControlChange, "control_change"),
        (MidiSignalKind::PitchBend, "pitch_bend"),
        (MidiSignalKind::ProgramChange, "program_change"),
    ];

    mod serde {
        use super::*;

        #[test]
        fn writes_kind_name_for_every_kind() {
            let written: Vec<serde_json::Value> = NAMES
                .iter()
                .map(|(kind, _)| serde_json::to_value(kind).unwrap())
                .collect();
            let expected: Vec<serde_json::Value> = NAMES
                .iter()
                .map(|(_, name)| serde_json::json!(name))
                .collect();

            assert_eq!(written, expected);
        }

        #[test]
        fn reads_kind_name_for_every_kind() {
            let read: Vec<MidiSignalKind> = NAMES
                .iter()
                .map(|(_, name)| serde_json::from_value(serde_json::json!(name)).unwrap())
                .collect();
            let expected: Vec<MidiSignalKind> = NAMES.iter().map(|(kind, _)| *kind).collect();

            assert_eq!(read, expected);
        }

        #[test]
        fn rejects_unknown_kind_name() {
            assert!(
                serde_json::from_value::<MidiSignalKind>(serde_json::json!("aftertouch")).is_err()
            );
        }
    }

    mod event_kind {
        use super::*;

        #[test]
        fn is_input_prefix_plus_kind_name_for_every_kind() {
            let kinds: Vec<String> = NAMES
                .iter()
                .map(|(kind, _)| kind.event_kind().to_string())
                .collect();
            let expected: Vec<String> = NAMES
                .iter()
                .map(|(_, name)| format!("{}{name}", event_kinds::INPUT_PREFIX))
                .collect();

            assert_eq!(kinds, expected);
        }
    }
}
