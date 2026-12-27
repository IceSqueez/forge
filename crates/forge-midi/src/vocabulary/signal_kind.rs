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
    use rstest::rstest;

    mod serde {
        use super::*;

        #[rstest]
        #[case::note_on(MidiSignalKind::NoteOn, "note_on")]
        #[case::note_off(MidiSignalKind::NoteOff, "note_off")]
        #[case::control_change(MidiSignalKind::ControlChange, "control_change")]
        #[case::pitch_bend(MidiSignalKind::PitchBend, "pitch_bend")]
        #[case::program_change(MidiSignalKind::ProgramChange, "program_change")]
        fn writes_kind_name(#[case] kind: MidiSignalKind, #[case] name: &str) {
            assert_eq!(serde_json::to_value(kind).unwrap(), serde_json::json!(name));
        }

        #[rstest]
        #[case::note_on(MidiSignalKind::NoteOn, "note_on")]
        #[case::note_off(MidiSignalKind::NoteOff, "note_off")]
        #[case::control_change(MidiSignalKind::ControlChange, "control_change")]
        #[case::pitch_bend(MidiSignalKind::PitchBend, "pitch_bend")]
        #[case::program_change(MidiSignalKind::ProgramChange, "program_change")]
        fn reads_kind_name(#[case] kind: MidiSignalKind, #[case] name: &str) {
            let back: MidiSignalKind = serde_json::from_value(serde_json::json!(name)).unwrap();
            assert_eq!(back, kind);
        }

        #[rstest]
        #[case::unknown("aftertouch")]
        #[case::variant_spelling("NoteOn")]
        #[case::event_kind_prefixed("midi.input.note_on")]
        #[case::empty("")]
        fn rejects_kind_name(#[case] bad: &str) {
            assert!(serde_json::from_value::<MidiSignalKind>(serde_json::json!(bad)).is_err());
        }
    }

    mod event_kind {
        use super::*;

        #[rstest]
        #[case::note_on(MidiSignalKind::NoteOn, "note_on")]
        #[case::note_off(MidiSignalKind::NoteOff, "note_off")]
        #[case::control_change(MidiSignalKind::ControlChange, "control_change")]
        #[case::pitch_bend(MidiSignalKind::PitchBend, "pitch_bend")]
        #[case::program_change(MidiSignalKind::ProgramChange, "program_change")]
        fn is_input_prefix_plus_kind_name(#[case] kind: MidiSignalKind, #[case] name: &str) {
            assert_eq!(
                kind.event_kind(),
                format!("{}{name}", event_kinds::INPUT_PREFIX)
            );
        }
    }
}
