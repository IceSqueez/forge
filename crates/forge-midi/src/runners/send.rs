use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigProblem, ConfigReason, ConfigSpec, Interpolation, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TextEditor, TextField,
    TypedField, ValueBounds,
};
use forge_types::{ArgStack, MessageRef, SubActionConfig, SubActionTelemetry, Variant};

use super::byte_field::ByteField;
use super::step_failure;
use crate::events::MidiOutMessage;
use crate::sink::MidiSink;
use crate::vocabulary::OutMessageKind;
use crate::vocabulary::config_keys::send;
use crate::vocabulary::limits::{CHANNEL_MAX, DATA_BYTE_MAX};
use crate::vocabulary::messages::RAW_BYTES_SHAPE;
use crate::vocabulary::sub_action_ids;

const KIND_ID: &str = sub_action_ids::SEND;
const MIDDLE_C: i64 = 60;
const LOWEST: i64 = 0;

const PORT: TextField = TextField {
    key: send::PORT,
    label: "Output Port",
    editor: TextEditor::Line {
        placeholder: "Synth",
    },
    default: "",
    required: true,
};

const MESSAGE_KIND: ChoiceField<OutMessageKind> = ChoiceField {
    key: send::MESSAGE_KIND,
    label: "Message Kind",
    default: OutMessageKind::NoteOn,
};

pub(crate) const NOTE: ByteField = ByteField {
    key: send::NOTE,
    label: "Note (NoteOn/NoteOff)",
    default: MIDDLE_C,
    max: DATA_BYTE_MAX,
    seeds_default: true,
    shown_one_based: false,
};

pub(crate) const VELOCITY: ByteField = ByteField {
    key: send::VELOCITY,
    label: "Velocity (NoteOn/NoteOff)",
    default: DATA_BYTE_MAX,
    max: DATA_BYTE_MAX,
    seeds_default: true,
    shown_one_based: false,
};

const CONTROLLER: ByteField = ByteField {
    key: send::CONTROLLER,
    label: "Controller (CC)",
    default: LOWEST,
    max: DATA_BYTE_MAX,
    seeds_default: false,
    shown_one_based: false,
};

const VALUE: ByteField = ByteField {
    key: send::VALUE,
    label: "Value (CC)",
    default: LOWEST,
    max: DATA_BYTE_MAX,
    seeds_default: false,
    shown_one_based: false,
};

const CHANNEL: ByteField = ByteField {
    key: send::CHANNEL,
    label: "Channel (1-16)",
    default: LOWEST,
    max: CHANNEL_MAX,
    seeds_default: true,
    shown_one_based: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &PORT,
    &MESSAGE_KIND,
    &NOTE,
    &VELOCITY,
    &CONTROLLER,
    &VALUE,
    &CHANNEL,
]);

fn read_message(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<MidiOutMessage, ConfigProblem> {
    Ok(match MESSAGE_KIND.read(config, args)? {
        OutMessageKind::NoteOn => MidiOutMessage::NoteOn {
            note: NOTE.read(config, args)?,
            velocity: VELOCITY.read(config, args)?,
            channel: CHANNEL.read(config, args)?,
        },
        OutMessageKind::NoteOff => MidiOutMessage::NoteOff {
            note: NOTE.read(config, args)?,
            velocity: VELOCITY.read(config, args)?,
            channel: CHANNEL.read(config, args)?,
        },
        OutMessageKind::ControlChange => MidiOutMessage::ControlChange {
            controller: CONTROLLER.read(config, args)?,
            value: VALUE.read(config, args)?,
            channel: CHANNEL.read(config, args)?,
        },
        OutMessageKind::Raw => MidiOutMessage::Raw(read_raw_bytes(config)?),
    })
}

fn read_raw_bytes(config: &SubActionConfig) -> Result<Vec<u8>, ConfigProblem> {
    let invalid = |reason| ConfigProblem::field(send::RAW_BYTES, reason);
    let items = match config.get(send::RAW_BYTES) {
        Some(Variant::Array(items)) if !items.is_empty() => items,
        Some(Variant::Array(_)) | None => return Err(invalid(ConfigReason::Required)),
        Some(_) => {
            return Err(invalid(ConfigReason::Coded(MessageRef::new(
                RAW_BYTES_SHAPE,
            ))));
        }
    };
    items
        .iter()
        .map(|item| match item {
            Variant::Int(number) => u8::try_from(*number).map_err(|_| {
                invalid(ConfigReason::OutOfRange(ValueBounds::between(
                    u8::MIN,
                    u8::MAX,
                )))
            }),
            _ => Err(invalid(ConfigReason::NotANumber)),
        })
        .collect()
}

pub(crate) struct MidiSendRunner {
    sink: Arc<dyn MidiSink>,
}

impl MidiSendRunner {
    pub(crate) fn new(sink: Arc<dyn MidiSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for MidiSendRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Send MIDI Message"
    }
    fn summary(&self) -> &str {
        "Sends a MIDI message (Note On, Note Off, CC, or raw) to an output port."
    }
    fn search_text(&self) -> &str {
        "midi send note on off cc raw output port"
    }
    fn icon_name(&self) -> &str {
        "music"
    }
}

#[async_trait]
impl SubActionRunner for MidiSendRunner {
    fn id(&self) -> &str {
        KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        match MESSAGE_KIND.peek(config, interpolation)? {
            Some(OutMessageKind::Raw) => read_raw_bytes(config).map(drop),
            _ => Ok(()),
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let read = PORT
            .read(config, ctx.arg_stack)
            .and_then(|port| Ok((port, read_message(config, ctx.arg_stack)?)));
        let (port, message) = match read {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = step_failure::outcome(&self.sink.send_output(&port, &message).await);
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use forge_registry::{ConfigProblem, ConfigReason, RunContext, SubActionRunner, ValueBounds};
    use forge_types::{ArgStack, EventId, SubActionOutcome, Variant};
    use rstest::rstest;

    use super::*;
    use crate::client::MidiClient;
    use crate::error::MidiError;
    use crate::sink::MidiSink;
    use crate::testing::{MockMidiBackend, output_port};

    #[derive(Default)]
    struct RecordingSink {
        sent: Mutex<Vec<(String, MidiOutMessage)>>,
    }

    impl RecordingSink {
        fn sent(&self) -> Vec<(String, MidiOutMessage)> {
            self.sent.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl MidiSink for RecordingSink {
        async fn send_output(
            &self,
            port_name: &str,
            message: &MidiOutMessage,
        ) -> Result<(), MidiError> {
            self.sent
                .lock()
                .unwrap()
                .push((port_name.to_owned(), message.clone()));
            Ok(())
        }
    }

    fn client_with_output_port(port: &str) -> (Arc<MidiClient>, Arc<MockMidiBackend>) {
        let backend = Arc::new(MockMidiBackend::new(vec![], vec![output_port(port)]));
        let client = MidiClient::start(
            Arc::new(NullPublisher),
            Arc::clone(&backend) as Arc<dyn crate::backend::MidiBackend>,
        );
        (client, backend)
    }

    fn make_run_context<'a>(stack: &'a ArgStack) -> RunContext<'a> {
        RunContext::leaf(stack, 0, EventId::new(), &NullPublisher)
    }

    fn step(kind: &str, entries: &[(&str, Variant)]) -> SubActionConfig {
        let mut config = BTreeMap::from([
            ("port".to_owned(), Variant::String("Out".to_owned())),
            ("message_kind".to_owned(), Variant::String(kind.to_owned())),
        ]);
        for (key, value) in entries {
            config.insert((*key).to_owned(), value.clone());
        }
        config
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn bytes(values: &[i64]) -> Variant {
        Variant::Array(values.iter().copied().map(Variant::Int).collect())
    }

    fn invalid(field: &str, reason: ConfigReason) -> SubActionOutcome {
        let message = ConfigProblem::field(field, reason).message(|keys| {
            forge_types::MessageArg::StepFields {
                kind: KIND_ID.to_owned(),
                keys: keys.to_vec(),
            }
        });
        SubActionOutcome::Failed(message.into())
    }

    fn data_range() -> ConfigReason {
        ConfigReason::OutOfRange(ValueBounds::between(0, 127))
    }

    fn channel_range() -> ConfigReason {
        ConfigReason::OutOfRange(ValueBounds::between(0, 15))
    }

    fn byte_range() -> ConfigReason {
        ConfigReason::OutOfRange(ValueBounds::between(0, 255))
    }

    async fn run_recorded(
        config: &SubActionConfig,
        stack: &ArgStack,
    ) -> (SubActionOutcome, Vec<(String, MidiOutMessage)>) {
        let sink = Arc::new(RecordingSink::default());
        let runner = MidiSendRunner::new(Arc::clone(&sink) as Arc<dyn MidiSink>);
        let (telemetry, _) = runner.execute(config, &make_run_context(stack)).await;
        (telemetry.outcome, sink.sent())
    }

    async fn run_through_client(
        config: &SubActionConfig,
    ) -> (SubActionOutcome, Vec<(String, Vec<u8>)>) {
        let (client, backend) = client_with_output_port("Out");
        let runner = MidiSendRunner::new(client as Arc<dyn MidiSink>);
        let stack = ArgStack::new();
        let (telemetry, _) = runner.execute(config, &make_run_context(&stack)).await;
        (telemetry.outcome, backend.sent_outputs())
    }

    mod execute {
        use super::*;

        #[rstest]
        #[case::note_on(
            step("note_on", &[("note", Variant::Int(72)), ("velocity", Variant::Int(64)), ("channel", Variant::Int(0))]),
            vec![0x90, 72, 64],
        )]
        #[case::control_change(
            step("cc", &[("controller", Variant::Int(7)), ("value", Variant::Int(100)), ("channel", Variant::Int(1))]),
            vec![0xB1, 7, 100],
        )]
        #[tokio::test]
        async fn writes_wire_bytes_through_client(
            #[case] config: SubActionConfig,
            #[case] expected: Vec<u8>,
        ) {
            let (_, sent) = run_through_client(&config).await;
            assert_eq!(sent, vec![("Out".to_owned(), expected)]);
        }

        #[tokio::test]
        async fn fails_with_port_not_found_when_port_unknown() {
            let mut config = step("raw", &[("raw_bytes", bytes(&[0x90, 60, 100]))]);
            config.insert("port".to_owned(), text("Ghost"));

            let (outcome, _) = run_through_client(&config).await;

            assert_eq!(
                outcome,
                SubActionOutcome::Failed(
                    forge_types::MessageRef::new(forge_types::MessageCode::from_static(
                        "midi",
                        "port_not_found"
                    ))
                    .with_arg("port", forge_types::VerbatimText::new("Ghost"))
                    .into()
                )
            );
        }

        #[tokio::test]
        async fn sends_nothing_when_port_unknown() {
            let mut config = step("raw", &[("raw_bytes", bytes(&[0x90, 60, 100]))]);
            config.insert("port".to_owned(), text("Ghost"));

            let (_, sent) = run_through_client(&config).await;

            assert!(sent.is_empty());
        }

        #[tokio::test]
        async fn fails_with_invalid_status_when_raw_starts_with_data_byte() {
            let config = step("raw", &[("raw_bytes", bytes(&[0x00]))]);

            let (outcome, _) = run_through_client(&config).await;

            assert_eq!(
                outcome,
                crate::runners::step_failure::outcome(&Err(MidiError::InvalidStatusByte(0x00)))
            );
        }

        #[rstest]
        #[case::upper_bounds(
            step("note_on", &[("note", Variant::Int(127)), ("velocity", Variant::Int(127)), ("channel", Variant::Int(15))]),
            MidiOutMessage::NoteOn { note: 127, velocity: 127, channel: 15 },
        )]
        #[case::lower_bounds(
            step("note_on", &[("note", Variant::Int(0)), ("velocity", Variant::Int(0)), ("channel", Variant::Int(0))]),
            MidiOutMessage::NoteOn { note: 0, velocity: 0, channel: 0 },
        )]
        #[case::templates_and_numeric_text(
            step("note_on", &[("note", text("%pitch%")), ("velocity", text("100")), ("channel", text("%ch%"))]),
            MidiOutMessage::NoteOn { note: 64, velocity: 100, channel: 9 },
        )]
        #[case::note_off_defaults_full_velocity(
            step("note_off", &[("note", Variant::Int(61))]),
            MidiOutMessage::NoteOff { note: 61, velocity: 127, channel: 0 },
        )]
        #[case::control_change_defaults_zero(
            step("cc", &[]),
            MidiOutMessage::ControlChange { controller: 0, value: 0, channel: 0 },
        )]
        #[case::raw_byte_bounds(
            step("raw", &[("raw_bytes", bytes(&[0xF0, 0, 255, 0xF7]))]),
            MidiOutMessage::Raw(vec![0xF0, 0, 255, 0xF7]),
        )]
        #[case::raw_ignores_note_fields(
            step("raw", &[("raw_bytes", bytes(&[0x90, 60, 1])), ("note", Variant::Int(500))]),
            MidiOutMessage::Raw(vec![0x90, 60, 1]),
        )]
        #[tokio::test]
        async fn sends_configured_message(
            #[case] config: SubActionConfig,
            #[case] expected: MidiOutMessage,
        ) {
            let stack = ArgStack::new()
                .set("pitch".to_owned(), Variant::Int(64))
                .set("ch".to_owned(), text("9"));

            let (_, sent) = run_recorded(&config, &stack).await;

            assert_eq!(sent, vec![("Out".to_owned(), expected)]);
        }

        #[rstest]
        #[case::note_over_127("note_on", "note", Variant::Int(128), data_range())]
        #[case::note_below_zero("note_on", "note", Variant::Int(-1), data_range())]
        #[case::note_on_velocity_over_127("note_on", "velocity", Variant::Int(128), data_range())]
        #[case::note_off_velocity_over_127("note_off", "velocity", Variant::Int(128), data_range())]
        #[case::note_off_velocity_below_zero("note_off", "velocity", Variant::Int(-1), data_range())]
        #[case::controller_over_127("cc", "controller", Variant::Int(128), data_range())]
        #[case::cc_value_over_127("cc", "value", Variant::Int(128), data_range())]
        #[case::channel_over_15("note_on", "channel", Variant::Int(16), channel_range())]
        #[case::channel_below_zero("cc", "channel", Variant::Int(-1), channel_range())]
        #[case::template_resolving_out_of_range("note_on", "note", text("%pitch%"), data_range())]
        #[case::non_numeric_text("note_on", "note", text("middle"), ConfigReason::NotANumber)]
        #[case::float("note_off", "velocity", Variant::Float(64.0), ConfigReason::NotANumber)]
        #[tokio::test]
        async fn fails_naming_invalid_number_field(
            #[case] kind: &str,
            #[case] key: &str,
            #[case] value: Variant,
            #[case] reason: ConfigReason,
        ) {
            let stack = ArgStack::new().set("pitch".to_owned(), Variant::Int(128));

            let (outcome, _) = run_recorded(&step(kind, &[(key, value)]), &stack).await;

            assert_eq!(outcome, invalid(key, reason));
        }

        #[tokio::test]
        async fn sends_nothing_when_number_field_invalid() {
            let config = step("note_on", &[("note", Variant::Int(128))]);

            let (_, sent) = run_recorded(&config, &ArgStack::new()).await;

            assert!(sent.is_empty());
        }

        #[rstest]
        #[case::missing(None)]
        #[case::blank(Some(text("  ")))]
        #[tokio::test]
        async fn fails_requiring_port_when_port_absent(#[case] port: Option<Variant>) {
            let mut config = step("note_on", &[]);
            config.remove("port");
            if let Some(port) = port {
                config.insert("port".to_owned(), port);
            }

            let (outcome, _) = run_recorded(&config, &ArgStack::new()).await;

            assert_eq!(outcome, invalid("port", ConfigReason::Required));
        }

        #[tokio::test]
        async fn sends_nothing_when_port_blank() {
            let config = step("note_on", &[("port", text("  "))]);

            let (_, sent) = run_recorded(&config, &ArgStack::new()).await;

            assert!(sent.is_empty());
        }

        #[tokio::test]
        async fn fails_naming_raw_bytes_when_byte_over_255() {
            let config = step("raw", &[("raw_bytes", bytes(&[0x90, 300]))]);

            let (outcome, _) = run_recorded(&config, &ArgStack::new()).await;

            assert_eq!(outcome, invalid("raw_bytes", byte_range()));
        }

        #[tokio::test]
        async fn sends_nothing_when_raw_byte_over_255() {
            let config = step("raw", &[("raw_bytes", bytes(&[0x90, 300]))]);

            let (_, sent) = run_recorded(&config, &ArgStack::new()).await;

            assert!(sent.is_empty());
        }
    }

    mod validate {
        use super::*;

        fn raw_bytes_problem(kind: &str, raw: Option<Variant>) -> Option<ConfigProblem> {
            let runner = MidiSendRunner::new(Arc::new(RecordingSink::default()));
            let mut config = step(kind, &[]);
            if let Some(value) = raw {
                config.insert("raw_bytes".to_owned(), value);
            }
            runner
                .validate_config(&config)
                .err()
                .map(|error| error.into_config_problem())
        }

        #[rstest]
        #[case::note_on_without_raw_bytes("note_on", None)]
        #[case::note_on_with_malformed_raw_bytes("note_on", Some(Variant::Bool(true)))]
        #[case::valid_raw("raw", Some(bytes(&[0x90, 60, 127])))]
        fn accepts_raw_bytes(#[case] kind: &str, #[case] raw: Option<Variant>) {
            assert_eq!(raw_bytes_problem(kind, raw), None);
        }

        #[rstest]
        #[case::missing(None, ConfigReason::Required)]
        #[case::empty(Some(bytes(&[])), ConfigReason::Required)]
        #[case::hex_text(
            Some(text("90 3C 7F")),
            ConfigReason::Coded(MessageRef::new(RAW_BYTES_SHAPE))
        )]
        #[case::byte_over_255(Some(bytes(&[0x90, 256])), byte_range())]
        #[case::byte_below_zero(Some(bytes(&[-1])), byte_range())]
        #[case::text_element(
            Some(Variant::Array(vec![Variant::Int(0x90), text("60")])),
            ConfigReason::NotANumber,
        )]
        fn rejects_raw_bytes_for_raw_kind(
            #[case] raw: Option<Variant>,
            #[case] reason: ConfigReason,
        ) {
            assert_eq!(
                raw_bytes_problem("raw", raw),
                Some(ConfigProblem::field("raw_bytes", reason))
            );
        }

        #[test]
        fn rejects_unknown_message_kind() {
            let runner = MidiSendRunner::new(Arc::new(RecordingSink::default()));

            let problem = runner
                .validate_config(&step("unknown", &[]))
                .unwrap_err()
                .into_config_problem();

            assert!(matches!(
                problem,
                ConfigProblem { field: Some(ref field), reason: ConfigReason::InvalidChoice(_) }
                    if field == "message_kind"
            ));
        }

        #[test]
        fn accepts_number_templates() {
            let runner = MidiSendRunner::new(Arc::new(RecordingSink::default()));
            let config = step(
                "note_on",
                &[("note", text("%pitch%")), ("channel", text("%ch%"))],
            );

            assert!(runner.validate_config(&config).is_ok());
        }
    }

    mod default_config {
        use super::*;

        #[test]
        fn matches_stored_shape() {
            let runner = MidiSendRunner::new(Arc::new(RecordingSink::default()));
            let stored: serde_json::Value = serde_json::from_str(
                r#"{"channel":{"type":"int","value":0},"message_kind":{"type":"string","value":"note_on"},"note":{"type":"int","value":60},"port":{"type":"string","value":""},"velocity":{"type":"int","value":127}}"#,
            )
            .unwrap();

            assert_eq!(
                serde_json::to_value(runner.default_config()).unwrap(),
                stored
            );
        }

        #[test]
        fn fails_validation_only_on_port() {
            let runner = MidiSendRunner::new(Arc::new(RecordingSink::default()));

            assert_eq!(
                runner
                    .validate_config(&runner.default_config())
                    .unwrap_err()
                    .into_config_problem(),
                ConfigProblem::field("port", ConfigReason::Required)
            );
        }
    }
}
