use forge_components::{ForgePalette, tr};
use forge_midi::vocabulary::config_keys::{CHANNEL, CONTROLLER, DEVICE, NOTE, PROGRAM};
use forge_midi::vocabulary::event_kinds::{
    CONTROL_CHANGE, NOTE_OFF, NOTE_ON, PITCH_BEND, PROGRAM_CHANGE,
};
use forge_midi::{MidiMonitorEvent, MidiSignalKind};
use forge_types::{TriggerConfig, Variant};
use gpui::Rgba;

const MIDI_NOTE_MAX: i64 = 127;
const SEMITONES_PER_OCTAVE: i64 = 12;
pub(crate) const MIDI_CHANNELS: i64 = 16;
const NOTE_NAMES: [&str; SEMITONES_PER_OCTAVE as usize] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub(crate) fn note_name(note: i64) -> String {
    let clamped = note.clamp(0, MIDI_NOTE_MAX);
    let octave = clamped / SEMITONES_PER_OCTAVE - 1;
    let name = NOTE_NAMES[(clamped % SEMITONES_PER_OCTAVE) as usize];
    format!("{name}{octave}")
}

pub(crate) fn shown_channel(stored: i64) -> i64 {
    stored.saturating_add(1)
}

pub(crate) fn stored_channel(shown: i64) -> i64 {
    shown - 1
}

pub(crate) fn selector_key(kind_id: &str) -> Option<&'static str> {
    match kind_id {
        NOTE_ON | NOTE_OFF => Some(NOTE),
        CONTROL_CHANGE => Some(CONTROLLER),
        PROGRAM_CHANGE => Some(PROGRAM),
        _ => None,
    }
}

pub(crate) fn kind_label(kind_id: &str) -> String {
    match kind_id {
        NOTE_ON => tr!("midi_signal_note_on"),
        NOTE_OFF => tr!("midi_signal_note_off"),
        CONTROL_CHANGE => tr!("midi_signal_control_change"),
        PROGRAM_CHANGE => tr!("midi_signal_program_change"),
        PITCH_BEND => tr!("midi_signal_pitch_bend"),
        other => other.to_owned(),
    }
}

pub(crate) fn short_kind_label(kind: MidiSignalKind) -> String {
    match kind {
        MidiSignalKind::NoteOn => tr!("midi_signal_note_on"),
        MidiSignalKind::NoteOff => tr!("midi_signal_note_off"),
        MidiSignalKind::ControlChange => tr!("midi_signal_control_change"),
        MidiSignalKind::PitchBend => tr!("midi_signal_pitch_short"),
        MidiSignalKind::ProgramChange => tr!("midi_signal_program_short"),
    }
}

pub(crate) fn kind_color(kind_id: &str, palette: &ForgePalette) -> Rgba {
    match kind_id {
        NOTE_ON => palette.success,
        NOTE_OFF => palette.text_faint,
        CONTROL_CHANGE | PITCH_BEND => palette.info,
        PROGRAM_CHANGE => palette.theme_brand,
        _ => palette.text_faint,
    }
}

fn config_int(config: &TriggerConfig, key: &str) -> Option<i64> {
    match config.get(key) {
        Some(Variant::Int(n)) => Some(*n),
        _ => None,
    }
}

fn config_text(config: &TriggerConfig, key: &str) -> Option<String> {
    match config.get(key) {
        Some(Variant::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MidiSignal {
    pub(crate) kind_id: String,
    pub(crate) selector: Option<i64>,
    pub(crate) channel: Option<i64>,
    pub(crate) device: Option<String>,
}

impl MidiSignal {
    pub(crate) fn from_monitor(event: &MidiMonitorEvent) -> Self {
        Self {
            kind_id: event.kind.event_kind().to_owned(),
            selector: event.number.map(i64::from),
            channel: Some(i64::from(event.channel)),
            device: Some(event.port_name.clone()),
        }
    }

    pub(crate) fn from_instance(kind_id: &str, config: &TriggerConfig) -> Self {
        Self {
            kind_id: kind_id.to_owned(),
            selector: selector_key(kind_id).and_then(|key| config_int(config, key)),
            channel: config_int(config, CHANNEL),
            device: config_text(config, DEVICE),
        }
    }

    pub(crate) fn is_complete(&self) -> bool {
        selector_key(&self.kind_id).is_none() || self.selector.is_some()
    }

    pub(crate) fn overrides(&self) -> TriggerConfig {
        let mut config = TriggerConfig::new();
        if let (Some(key), Some(value)) = (selector_key(&self.kind_id), self.selector) {
            config.insert(key.to_owned(), Variant::Int(value));
        }
        if let Some(channel) = self.channel {
            config.insert(CHANNEL.to_owned(), Variant::Int(channel));
        }
        if let Some(device) = &self.device {
            config.insert(DEVICE.to_owned(), Variant::String(device.clone()));
        }
        config
    }

    pub(crate) fn label(&self) -> String {
        let value = match self.selector {
            Some(n) if self.kind_id == NOTE_ON || self.kind_id == NOTE_OFF => note_name(n),
            Some(n) => n.to_string(),
            None => tr!("midi_value_any"),
        };
        match self.kind_id.as_str() {
            NOTE_ON => format!("Note {value}"),
            NOTE_OFF => format!("NoteOff {value}"),
            CONTROL_CHANGE => format!("CC {value}"),
            PROGRAM_CHANGE => format!("PC {value}"),
            PITCH_BEND => "Pitch".to_owned(),
            other => other.to_owned(),
        }
    }

    pub(crate) fn channel_label(&self) -> String {
        let value = match self.channel {
            Some(channel) => shown_channel(channel).to_string(),
            None => tr!("midi_value_any"),
        };
        format!("ch {value}")
    }
}

#[cfg(test)]
mod tests {
    use forge_midi::register_midi_triggers;
    use forge_registry::{FormField, TriggerRegistry};

    use super::*;
    use forge_midi::MidiSignalKind;
    use forge_midi::vocabulary::event_kinds::SIGNAL_KINDS;

    fn monitor_event(
        kind: MidiSignalKind,
        number: Option<u8>,
        channel: u8,
        port: &str,
    ) -> MidiMonitorEvent {
        MidiMonitorEvent {
            kind,
            port_name: port.to_owned(),
            channel,
            number,
            value: None,
        }
    }

    fn signal(
        kind: &str,
        selector: Option<i64>,
        channel: Option<i64>,
        device: Option<&str>,
    ) -> MidiSignal {
        MidiSignal {
            kind_id: kind.to_owned(),
            selector,
            channel,
            device: device.map(str::to_owned),
        }
    }

    fn optional_field_keys(fields: &[FormField]) -> Vec<&'static str> {
        fields
            .iter()
            .filter_map(|f| match f {
                FormField::Optional { key, .. } => Some(*key),
                _ => None,
            })
            .collect()
    }

    mod note_name {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::lowest_c(0, "C-1")]
        #[case::lowest_b(11, "B-1")]
        #[case::octave_zero_c(12, "C0")]
        #[case::b_below_middle_c(59, "B3")]
        #[case::middle_c(60, "C4")]
        #[case::sharp_above_middle_c(61, "C#4")]
        #[case::highest(127, "G9")]
        fn maps_to_scientific_pitch(#[case] note: i64, #[case] expected: &str) {
            assert_eq!(note_name(note), expected);
        }

        #[rstest]
        #[case::minus_one(-1, "C-1")]
        #[case::i64_min(i64::MIN, "C-1")]
        #[case::one_over_range(128, "G9")]
        #[case::i64_max(i64::MAX, "G9")]
        fn clamps_out_of_range(#[case] note: i64, #[case] expected: &str) {
            assert_eq!(note_name(note), expected);
        }
    }

    mod kind_label {
        use super::*;

        #[test]
        fn differs_from_raw_id_for_every_kind() {
            for kind in SIGNAL_KINDS {
                assert_ne!(kind_label(kind), kind, "{kind}");
            }
        }
    }

    mod overrides {
        use super::*;
        use rstest::rstest;

        #[test]
        fn keys_are_declared_by_descriptor_for_every_kind() {
            let mut registry = TriggerRegistry::new();
            register_midi_triggers(&mut registry).unwrap();

            for kind in SIGNAL_KINDS {
                let descriptor = registry
                    .get(kind)
                    .unwrap_or_else(|| panic!("{kind} is not a registered MIDI trigger"));
                let keys = optional_field_keys(&descriptor.config_fields());
                for key in selector_key(kind).into_iter().chain(["channel", "device"]) {
                    assert!(keys.contains(&key), "{kind} declares no {key} field");
                }
            }
        }

        #[rstest]
        #[case::note_on_full(signal(NOTE_ON, Some(60), Some(0), Some("Keys")))]
        #[case::note_on_any_channel_any_device(signal(NOTE_ON, Some(60), None, None))]
        #[case::note_off_last_channel(signal(NOTE_OFF, Some(0), Some(15), None))]
        #[case::control_change_device_only(signal(CONTROL_CHANGE, Some(7), None, Some("Pad")))]
        #[case::program_change_highest(signal(PROGRAM_CHANGE, Some(127), Some(9), None))]
        #[case::pitch_bend_full(signal(PITCH_BEND, None, Some(3), Some("Keys")))]
        #[case::pitch_bend_bare(signal(PITCH_BEND, None, None, None))]
        fn round_trip_through_from_instance(#[case] original: MidiSignal) {
            let restored = MidiSignal::from_instance(&original.kind_id, &original.overrides());

            assert_eq!(restored, original);
        }

        #[test]
        fn drops_selector_kind_cannot_carry() {
            let written = signal(PITCH_BEND, Some(5), Some(1), None).overrides();

            assert_eq!(written.keys().collect::<Vec<_>>(), vec!["channel"]);
        }
    }

    mod from_monitor {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::note_on(MidiSignalKind::NoteOn, Some(60), NOTE_ON)]
        #[case::note_off(MidiSignalKind::NoteOff, Some(48), NOTE_OFF)]
        #[case::control_change(MidiSignalKind::ControlChange, Some(7), CONTROL_CHANGE)]
        #[case::program_change(MidiSignalKind::ProgramChange, Some(10), PROGRAM_CHANGE)]
        #[case::pitch_bend(MidiSignalKind::PitchBend, None, PITCH_BEND)]
        fn maps_kind_with_its_fields(
            #[case] monitor_kind: MidiSignalKind,
            #[case] number: Option<u8>,
            #[case] kind_id: &str,
        ) {
            let event = monitor_event(monitor_kind, number, 9, "Keys");

            assert_eq!(
                MidiSignal::from_monitor(&event),
                signal(kind_id, number.map(i64::from), Some(9), Some("Keys"))
            );
        }
    }

    mod from_instance {
        use super::*;

        #[test]
        fn reads_empty_device_as_any() {
            let mut config = TriggerConfig::new();
            config.insert("device".to_owned(), Variant::String(String::new()));

            let restored = MidiSignal::from_instance(NOTE_ON, &config);

            assert_eq!(restored.device, None);
        }
    }

    mod is_complete {
        use super::*;

        #[test]
        fn requires_selector_only_for_selector_kinds() {
            for kind in SIGNAL_KINDS {
                assert_eq!(
                    signal(kind, None, None, None).is_complete(),
                    selector_key(kind).is_none(),
                    "{kind}"
                );
            }
        }

        #[test]
        fn accepts_every_kind_with_selector() {
            for kind in SIGNAL_KINDS {
                assert!(signal(kind, Some(1), None, None).is_complete(), "{kind}");
            }
        }
    }

    mod label {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::note_on_as_pitch(NOTE_ON, Some(60), "Note C4")]
        #[case::note_off_as_pitch(NOTE_OFF, Some(60), "NoteOff C4")]
        #[case::control_change_as_number(CONTROL_CHANGE, Some(7), "CC 7")]
        #[case::program_change_as_number(PROGRAM_CHANGE, Some(10), "PC 10")]
        #[case::pitch_bend_bare(PITCH_BEND, None, "Pitch")]
        fn renders_selector(
            #[case] kind: &str,
            #[case] selector: Option<i64>,
            #[case] expected: &str,
        ) {
            assert_eq!(signal(kind, selector, None, None).label(), expected);
        }

        #[test]
        fn keeps_kind_prefix_when_selector_missing() {
            let label = signal(CONTROL_CHANGE, None, None, None).label();

            assert!(label.starts_with("CC "), "{label}");
        }

        #[test]
        fn renders_no_number_when_selector_missing() {
            let label = signal(CONTROL_CHANGE, None, None, None).label();

            assert!(!label.chars().any(|c| c.is_ascii_digit()), "{label}");
        }
    }

    mod channel_label {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::first(0, "ch 1")]
        #[case::last(15, "ch 16")]
        fn renders_one_based_number(#[case] channel: i64, #[case] expected: &str) {
            assert_eq!(
                signal(NOTE_ON, None, Some(channel), None).channel_label(),
                expected
            );
        }

        #[test]
        fn keeps_prefix_for_any_channel() {
            let any = signal(NOTE_ON, None, None, None).channel_label();

            assert!(any.starts_with("ch "), "{any}");
        }

        #[test]
        fn renders_no_number_for_any_channel() {
            let any = signal(NOTE_ON, None, None, None).channel_label();

            assert!(!any.chars().any(|c| c.is_ascii_digit()), "{any}");
        }
    }
}
