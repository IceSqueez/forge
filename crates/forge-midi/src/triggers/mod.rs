mod cc;
mod config_read;
mod device_connected;
mod device_disconnected;
mod input;
mod note_fields;
mod note_off;
mod note_on;
mod pitch_bend;
mod port;
mod program_change;

use forge_registry::{RegistryError, TriggerRegistry};

pub fn register_midi_triggers(reg: &mut TriggerRegistry) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::MIDI_INTEGRATION.id);
    reg.register(Box::new(note_on::NOTE_ON_TRIGGER))?;
    reg.register(Box::new(note_off::NOTE_OFF_TRIGGER))?;
    reg.register(Box::new(cc::CONTROL_CHANGE_TRIGGER))?;
    reg.register(Box::new(pitch_bend::PITCH_BEND_TRIGGER))?;
    reg.register(Box::new(program_change::PROGRAM_CHANGE_TRIGGER))?;
    reg.register(Box::new(device_connected::DEVICE_CONNECTED_TRIGGER))?;
    reg.register(Box::new(device_disconnected::DEVICE_DISCONNECTED_TRIGGER))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_events::{Event, EventSource};
    use forge_registry::{FormField, joined_condition};
    use forge_types::{MessageArg, MessageCode, MessageRef, TriggerConfig, UserText, Variant};
    use rstest::rstest;

    use super::*;
    use crate::vocabulary::messages;

    fn registry() -> TriggerRegistry {
        let mut reg = TriggerRegistry::new();
        register_midi_triggers(&mut reg).unwrap();
        reg
    }

    fn message_mentions(message: &MessageRef, part: &MessageRef) -> bool {
        message == part
            || message.args().any(|(_, value)| match value {
                MessageArg::Message(nested) => message_mentions(nested, part),
                _ => false,
            })
    }

    fn mentions(text: &UserText, part: &MessageRef) -> bool {
        matches!(text, UserText::Message(message) if message_mentions(message, part))
    }

    fn input_event(kind: &str, port_name: &str) -> Event {
        Event::new(
            EventSource::Midi,
            kind,
            serde_json::json!({
                "note": 60,
                "velocity": 100,
                "controller": 7,
                "value": 64,
                "program": 10,
                "channel": 0,
                "port_name": port_name,
            }),
        )
    }

    fn channel_event(kind: &str, channel: i64) -> Event {
        Event::new(
            EventSource::Midi,
            kind,
            serde_json::json!({
                "note": 60,
                "velocity": 100,
                "controller": 7,
                "value": 64,
                "program": 10,
                "channel": channel,
                "port_name": "Pad",
            }),
        )
    }

    fn device_config(name: &str) -> TriggerConfig {
        BTreeMap::from([("device".to_owned(), Variant::String(name.to_owned()))])
    }

    fn int_config(key: &str, value: i64) -> TriggerConfig {
        BTreeMap::from([(key.to_owned(), Variant::Int(value))])
    }

    fn text_config(key: &str, value: &str) -> TriggerConfig {
        BTreeMap::from([(key.to_owned(), Variant::String(value.to_owned()))])
    }

    struct InputCase {
        id: &'static str,
        number_key: Option<&'static str>,
        number: i64,
        any_number: Option<MessageCode>,
        stack: &'static [(&'static str, i64)],
    }

    #[derive(Clone, Copy)]
    enum Input {
        NoteOn,
        NoteOff,
        ControlChange,
        PitchBend,
        ProgramChange,
    }

    impl Input {
        fn case(self) -> InputCase {
            match self {
                Input::NoteOn => InputCase {
                    id: "midi.input.note_on",
                    number_key: Some("note"),
                    number: 60,
                    any_number: Some(messages::CONDITION_ANY_NOTE),
                    stack: &[
                        ("midi.note", 60),
                        ("midi.velocity", 100),
                        ("midi.channel", 1),
                    ],
                },
                Input::NoteOff => InputCase {
                    id: "midi.input.note_off",
                    number_key: Some("note"),
                    number: 60,
                    any_number: Some(messages::CONDITION_ANY_NOTE),
                    stack: &[
                        ("midi.note", 60),
                        ("midi.velocity", 100),
                        ("midi.channel", 1),
                    ],
                },
                Input::ControlChange => InputCase {
                    id: "midi.input.control_change",
                    number_key: Some("controller"),
                    number: 7,
                    any_number: Some(messages::CONDITION_ANY_CONTROLLER),
                    stack: &[
                        ("midi.controller", 7),
                        ("midi.value", 64),
                        ("midi.channel", 1),
                    ],
                },
                Input::PitchBend => InputCase {
                    id: "midi.input.pitch_bend",
                    number_key: None,
                    number: 0,
                    any_number: None,
                    stack: &[("midi.value", 64), ("midi.channel", 1)],
                },
                Input::ProgramChange => InputCase {
                    id: "midi.input.program_change",
                    number_key: Some("program"),
                    number: 10,
                    any_number: Some(messages::CONDITION_ANY_PROGRAM),
                    stack: &[("midi.program", 10), ("midi.channel", 1)],
                },
            }
        }

        fn id(self) -> &'static str {
            self.case().id
        }

        fn number_key(self) -> &'static str {
            self.case().number_key.unwrap()
        }
    }

    mod device_filter {
        use super::*;

        #[rstest]
        fn is_offered_as_optional_field(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let fields = registry().get(input.id()).unwrap().config_fields();
            assert!(
                fields
                    .iter()
                    .any(|f| matches!(f, FormField::Optional { key: "device", .. }))
            );
        }

        #[rstest]
        fn matches_configured_device(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let reg = registry();
            assert!(reg.get(input.id()).unwrap().matches_trigger(
                &device_config("Launchkey"),
                &input_event(input.id(), "Launchkey")
            ));
        }

        #[rstest]
        fn rejects_other_device(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let reg = registry();
            assert!(!reg.get(input.id()).unwrap().matches_trigger(
                &device_config("Launchkey"),
                &input_event(input.id(), "Keystation")
            ));
        }

        #[rstest]
        fn appears_in_condition_display(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let display = registry()
                .get(input.id())
                .unwrap()
                .condition_display(&device_config("Launchkey"));
            assert!(mentions(&display, &messages::condition_device("Launchkey")));
        }

        #[rstest]
        fn empty_matches_any_device(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
            #[values("Launchkey", "Keystation")] port: &str,
        ) {
            let reg = registry();
            assert!(
                reg.get(input.id())
                    .unwrap()
                    .matches_trigger(&device_config(""), &input_event(input.id(), port))
            );
        }

        #[rstest]
        fn empty_is_omitted_from_condition_display(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let display = registry()
                .get(input.id())
                .unwrap()
                .condition_display(&device_config(""));
            assert!(!mentions(&display, &messages::condition_device("")));
        }
    }

    mod input_kind {
        use super::*;

        #[rstest]
        fn matches_only_own_kind_when_unfiltered(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            event: Input,
        ) {
            let reg = registry();
            assert_eq!(
                reg.get(input.id())
                    .unwrap()
                    .matches_trigger(&BTreeMap::new(), &input_event(event.id(), "Pad")),
                input.id() == event.id()
            );
        }

        #[rstest]
        fn rejects_port_event(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
            #[values("midi.port.added", "midi.port.removed")] port_kind: &str,
        ) {
            let reg = registry();
            assert!(
                !reg.get(input.id())
                    .unwrap()
                    .matches_trigger(&BTreeMap::new(), &input_event(port_kind, "Pad"))
            );
        }
    }

    mod number_filter {
        use super::*;

        #[rstest]
        fn matches_exact_number(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let reg = registry();
            let config = int_config(input.number_key(), input.case().number);
            assert!(
                reg.get(input.id())
                    .unwrap()
                    .matches_trigger(&config, &input_event(input.id(), "Pad"))
            );
        }

        #[rstest]
        fn rejects_adjacent_number(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let reg = registry();
            let config = int_config(input.number_key(), input.case().number + 1);
            assert!(
                !reg.get(input.id())
                    .unwrap()
                    .matches_trigger(&config, &input_event(input.id(), "Pad"))
            );
        }

        #[test]
        fn pitch_bend_ignores_number() {
            let reg = registry();
            let id = Input::PitchBend.id();
            assert!(
                reg.get(id)
                    .unwrap()
                    .matches_trigger(&int_config("note", 1), &input_event(id, "Pad"))
            );
        }

        #[rstest]
        #[case::minus_one(|_| -1)]
        #[case::one_byte_below(|number| number - 256)]
        #[case::one_byte_above(|number| number + 256)]
        #[case::thirty_two_bits_above(|number| number + (1 << 32))]
        #[case::i64_min(|_| i64::MIN)]
        #[case::i64_max(|_| i64::MAX)]
        fn rejects_invalid_number(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::ProgramChange
            )]
            input: Input,
            #[case] bad: fn(i64) -> i64,
        ) {
            let reg = registry();
            let config = int_config(input.number_key(), bad(input.case().number));
            assert!(
                !reg.get(input.id())
                    .unwrap()
                    .matches_trigger(&config, &input_event(input.id(), "Pad"))
            );
        }

        #[rstest]
        fn rejects_event_missing_number(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let reg = registry();
            let bare = Event::new(
                EventSource::Midi,
                input.id(),
                serde_json::json!({ "channel": 0, "port_name": "Pad" }),
            );
            let config = int_config(input.number_key(), input.case().number);
            assert!(!reg.get(input.id()).unwrap().matches_trigger(&config, &bare));
        }
    }

    mod channel_filter {
        use super::*;

        #[rstest]
        #[case::lowest(0)]
        #[case::highest(15)]
        fn matches_exact_channel(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
            #[case] channel: i64,
        ) {
            let reg = registry();
            assert!(reg.get(input.id()).unwrap().matches_trigger(
                &int_config("channel", channel),
                &channel_event(input.id(), channel)
            ));
        }

        #[rstest]
        #[case::one_above_lowest(0, 1)]
        #[case::one_above_highest(15, 16)]
        fn rejects_other_channel(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
            #[case] event_channel: i64,
            #[case] filter: i64,
        ) {
            let reg = registry();
            assert!(!reg.get(input.id()).unwrap().matches_trigger(
                &int_config("channel", filter),
                &channel_event(input.id(), event_channel)
            ));
        }

        #[rstest]
        #[case::minus_one(-1)]
        #[case::sixteen(16)]
        #[case::one_byte_above(256)]
        #[case::thirty_two_bits(1 << 32)]
        #[case::i64_min(i64::MIN)]
        #[case::i64_max(i64::MAX)]
        fn rejects_out_of_range_channel(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
            #[case] bad: i64,
        ) {
            let reg = registry();
            assert!(
                !reg.get(input.id())
                    .unwrap()
                    .matches_trigger(&int_config("channel", bad), &channel_event(input.id(), 0))
            );
        }

        #[rstest]
        fn rejects_event_missing_channel(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let reg = registry();
            let bare = Event::new(
                EventSource::Midi,
                input.id(),
                serde_json::json!({ "port_name": "Pad" }),
            );
            assert!(
                !reg.get(input.id())
                    .unwrap()
                    .matches_trigger(&int_config("channel", 0), &bare)
            );
        }
    }

    mod input_args {
        use super::*;

        #[rstest]
        fn expose_own_variables(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let stack = registry()
                .get(input.id())
                .unwrap()
                .build_arg_stack(&channel_event(input.id(), 1));
            let expected: Vec<(&str, Option<Variant>)> = input
                .case()
                .stack
                .iter()
                .map(|(name, value)| (*name, Some(Variant::Int(*value))))
                .chain([("midi.port", Some(Variant::String("Pad".to_owned())))])
                .collect();
            let actual: Vec<(&str, Option<Variant>)> = expected
                .iter()
                .map(|(name, _)| (*name, stack.get(name).cloned()))
                .collect();
            assert_eq!(actual, expected);
        }

        #[rstest]
        fn omit_foreign_variables(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let stack = registry()
                .get(input.id())
                .unwrap()
                .build_arg_stack(&channel_event(input.id(), 1));
            let own = input.case().stack;
            let foreign: Vec<&str> = [
                "midi.note",
                "midi.velocity",
                "midi.controller",
                "midi.program",
                "midi.value",
            ]
            .into_iter()
            .filter(|name| !own.iter().any(|(own_name, _)| own_name == name))
            .filter(|name| stack.get(name).is_some())
            .collect();
            assert!(foreign.is_empty(), "{foreign:?}");
        }
    }

    mod condition_display {
        use super::*;

        #[rstest]
        fn names_any_number_with_any_channel_when_unfiltered(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let unfiltered = input
                .case()
                .any_number
                .map(MessageRef::new)
                .into_iter()
                .chain([messages::CONDITION_ANY_CHANNEL.into()]);
            assert_eq!(
                registry()
                    .get(input.id())
                    .unwrap()
                    .condition_display(&BTreeMap::new()),
                joined_condition(unfiltered)
            );
        }

        #[rstest]
        fn names_channel_filter(
            #[values(
                Input::NoteOn,
                Input::NoteOff,
                Input::ControlChange,
                Input::PitchBend,
                Input::ProgramChange
            )]
            input: Input,
        ) {
            let display = registry()
                .get(input.id())
                .unwrap()
                .condition_display(&int_config("channel", 2));
            assert!(mentions(&display, &messages::condition_channel(2)));
        }
    }

    fn port_event(kind: &str, payload: serde_json::Value) -> Event {
        Event::new(EventSource::Midi, kind, payload)
    }

    mod port_trigger {
        use super::*;

        #[rstest]
        #[case::connected_on_added("midi.device.connected", "midi.port.added", true)]
        #[case::connected_not_on_removed("midi.device.connected", "midi.port.removed", false)]
        #[case::disconnected_on_removed("midi.device.disconnected", "midi.port.removed", true)]
        #[case::disconnected_not_on_added("midi.device.disconnected", "midi.port.added", false)]
        #[case::connected_not_on_note_on("midi.device.connected", "midi.input.note_on", false)]
        fn matches_own_port_event(#[case] id: &str, #[case] kind: &str, #[case] expected: bool) {
            let event = port_event(
                kind,
                serde_json::json!({ "port_name": "Pad", "direction": "input" }),
            );
            assert_eq!(
                registry()
                    .get(id)
                    .unwrap()
                    .matches_trigger(&BTreeMap::new(), &event),
                expected
            );
        }

        #[rstest]
        #[case::same_direction("output", true)]
        #[case::other_direction("input", false)]
        #[case::empty_matches_any("", true)]
        fn filters_on_direction(
            #[values(("midi.device.connected", "midi.port.added"), ("midi.device.disconnected", "midi.port.removed"))]
            trigger: (&str, &str),
            #[case] direction: &str,
            #[case] expected: bool,
        ) {
            let (id, kind) = trigger;
            let output = port_event(
                kind,
                serde_json::json!({ "port_name": "Synth", "direction": "output" }),
            );
            assert_eq!(
                registry()
                    .get(id)
                    .unwrap()
                    .matches_trigger(&text_config("direction", direction), &output),
                expected
            );
        }
    }

    mod port_args {
        use super::*;

        #[rstest]
        #[case::name("midi.device.name", "Pad")]
        #[case::direction("midi.device.direction", "input")]
        fn expose_event_field(
            #[values(("midi.device.connected", "midi.port.added"), ("midi.device.disconnected", "midi.port.removed"))]
            trigger: (&str, &str),
            #[case] variable: &str,
            #[case] expected: &str,
        ) {
            let (id, kind) = trigger;
            let stack = registry().get(id).unwrap().build_arg_stack(&port_event(
                kind,
                serde_json::json!({ "port_name": "Pad", "direction": "input" }),
            ));
            assert_eq!(
                stack.get(variable),
                Some(&Variant::String(expected.to_owned()))
            );
        }

        #[rstest]
        fn omit_name_when_event_lacks_it(
            #[values(("midi.device.connected", "midi.port.added"), ("midi.device.disconnected", "midi.port.removed"))]
            trigger: (&str, &str),
        ) {
            let (id, kind) = trigger;
            let stack = registry().get(id).unwrap().build_arg_stack(&port_event(
                kind,
                serde_json::json!({ "direction": "input" }),
            ));
            assert_eq!(stack.get("midi.device.name"), None);
        }
    }
}
