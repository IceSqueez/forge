use std::pin::Pin;

use serde_json::{Map, Value};
use tokio::sync::broadcast;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::events::{MidiEvent, MidiMonitorEvent};
use crate::vocabulary::MidiSignalKind;
use crate::vocabulary::fields::input as fields;

const MONITOR_CAPACITY: usize = 256;

pub(crate) type MidiMonitorStream =
    Pin<Box<dyn tokio_stream::Stream<Item = MidiMonitorEvent> + Send + 'static>>;

pub(crate) type MonitorTx = broadcast::Sender<MidiMonitorEvent>;

pub(crate) fn make_monitor_state() -> MonitorTx {
    let (tx, _) = broadcast::channel(MONITOR_CAPACITY);
    tx
}

pub(crate) fn subscribe(tx: &MonitorTx) -> MidiMonitorStream {
    let rx = tx.subscribe();
    Box::pin(BroadcastStream::new(rx).filter_map(|r| r.ok()))
}

pub(crate) fn to_monitor_event(event: &MidiEvent, port_name: &str) -> MidiMonitorEvent {
    let (kind, channel, number, value) = match *event {
        MidiEvent::NoteOn {
            note,
            velocity,
            channel,
        } => (
            MidiSignalKind::NoteOn,
            channel,
            Some(note),
            Some(u16::from(velocity)),
        ),
        MidiEvent::NoteOff {
            note,
            velocity,
            channel,
        } => (
            MidiSignalKind::NoteOff,
            channel,
            Some(note),
            Some(u16::from(velocity)),
        ),
        MidiEvent::ControlChange {
            controller,
            value,
            channel,
        } => (
            MidiSignalKind::ControlChange,
            channel,
            Some(controller),
            Some(u16::from(value)),
        ),
        MidiEvent::PitchBend { value, channel } => {
            (MidiSignalKind::PitchBend, channel, None, Some(value))
        }
        MidiEvent::ProgramChange { program, channel } => {
            (MidiSignalKind::ProgramChange, channel, Some(program), None)
        }
    };
    MidiMonitorEvent {
        kind,
        port_name: port_name.to_owned(),
        channel,
        number,
        value,
    }
}

pub(crate) fn bus_payload(signal: &MidiMonitorEvent) -> Value {
    let mut payload = Map::new();
    if let (Some(key), Some(number)) = (signal.kind.number_field(), signal.number) {
        payload.insert(key.to_owned(), Value::from(number));
    }
    if let (Some(key), Some(value)) = (signal.kind.value_field(), signal.value) {
        payload.insert(key.to_owned(), Value::from(value));
    }
    payload.insert(fields::CHANNEL.to_owned(), Value::from(signal.channel));
    payload.insert(
        fields::PORT_NAME.to_owned(),
        Value::from(signal.port_name.as_str()),
    );
    Value::Object(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use serde_json::json;

    fn monitor(
        kind: MidiSignalKind,
        number: Option<u8>,
        value: Option<u16>,
        channel: u8,
    ) -> MidiMonitorEvent {
        MidiMonitorEvent {
            kind,
            port_name: "Deck".to_owned(),
            channel,
            number,
            value,
        }
    }

    mod monitor_event {
        use super::*;

        #[rstest]
        #[case::note_on(
            MidiEvent::NoteOn { note: 60, velocity: 100, channel: 1 },
            monitor(MidiSignalKind::NoteOn, Some(60), Some(100), 1),
        )]
        #[case::note_off(
            MidiEvent::NoteOff { note: 48, velocity: 64, channel: 2 },
            monitor(MidiSignalKind::NoteOff, Some(48), Some(64), 2),
        )]
        #[case::control_change(
            MidiEvent::ControlChange { controller: 7, value: 127, channel: 3 },
            monitor(MidiSignalKind::ControlChange, Some(7), Some(127), 3),
        )]
        #[case::pitch_bend(
            MidiEvent::PitchBend { value: 16383, channel: 4 },
            monitor(MidiSignalKind::PitchBend, None, Some(16383), 4),
        )]
        #[case::program_change(
            MidiEvent::ProgramChange { program: 42, channel: 5 },
            monitor(MidiSignalKind::ProgramChange, Some(42), None, 5),
        )]
        fn carries_kind_number_value_channel(
            #[case] event: MidiEvent,
            #[case] expected: MidiMonitorEvent,
        ) {
            assert_eq!(to_monitor_event(&event, "Deck"), expected);
        }
    }

    mod bus_payload {
        use super::*;

        #[rstest]
        #[case::note_on(
            monitor(MidiSignalKind::NoteOn, Some(60), Some(100), 1),
            json!({ "note": 60, "velocity": 100, "channel": 1, "port_name": "Deck" }),
        )]
        #[case::note_on_top_note_zero_velocity(
            monitor(MidiSignalKind::NoteOn, Some(127), Some(0), 15),
            json!({ "note": 127, "velocity": 0, "channel": 15, "port_name": "Deck" }),
        )]
        #[case::note_off(
            monitor(MidiSignalKind::NoteOff, Some(48), Some(64), 2),
            json!({ "note": 48, "velocity": 64, "channel": 2, "port_name": "Deck" }),
        )]
        #[case::control_change(
            monitor(MidiSignalKind::ControlChange, Some(7), Some(127), 3),
            json!({ "controller": 7, "value": 127, "channel": 3, "port_name": "Deck" }),
        )]
        #[case::pitch_bend(
            monitor(MidiSignalKind::PitchBend, None, Some(16383), 4),
            json!({ "value": 16383, "channel": 4, "port_name": "Deck" }),
        )]
        #[case::program_change(
            monitor(MidiSignalKind::ProgramChange, Some(42), None, 5),
            json!({ "program": 42, "channel": 5, "port_name": "Deck" }),
        )]
        fn matches_wire_shape(#[case] signal: MidiMonitorEvent, #[case] expected: Value) {
            assert_eq!(super::super::bus_payload(&signal), expected);
        }

        #[rstest]
        #[case::pitch_bend_number(
            monitor(MidiSignalKind::PitchBend, Some(9), Some(1), 0),
            json!({ "value": 1, "channel": 0, "port_name": "Deck" }),
        )]
        #[case::program_change_value(
            monitor(MidiSignalKind::ProgramChange, Some(1), Some(9), 0),
            json!({ "program": 1, "channel": 0, "port_name": "Deck" }),
        )]
        fn omits_field_kind_does_not_carry(
            #[case] signal: MidiMonitorEvent,
            #[case] expected: Value,
        ) {
            assert_eq!(super::super::bus_payload(&signal), expected);
        }
    }
}
