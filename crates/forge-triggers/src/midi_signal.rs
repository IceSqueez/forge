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
