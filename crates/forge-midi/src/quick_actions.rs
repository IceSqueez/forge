use forge_platform_core::{QuickAction, QuickActionAccent, QuickActions};
use forge_registry::ConfigChoice;
use forge_types::{MessageCode, RecoverMutex, SubActionConfig, Variant};

use crate::client::MidiClient;
use crate::decode::NOTE_ON_STATUS;
use crate::runners::{NOTE, VELOCITY};
use crate::vocabulary::config_keys::send;
use crate::vocabulary::limits::DATA_BYTE_MAX;
use crate::vocabulary::sub_action_ids;
use crate::vocabulary::{OutMessageKind, labels};

const CHANNEL_VOLUME_CONTROLLER: i64 = 7;
const RELEASE_VELOCITY: i64 = 0;

fn raw_note_on() -> Variant {
    Variant::Array(vec![
        Variant::Int(i64::from(NOTE_ON_STATUS)),
        Variant::Int(NOTE.default),
        Variant::Int(VELOCITY.default),
    ])
}

fn send_action(
    label: MessageCode,
    icon: &str,
    enabled: bool,
    config: SubActionConfig,
) -> QuickAction {
    QuickAction::new(label, icon, QuickActionAccent::Brand, sub_action_ids::SEND)
        .enabled_if(enabled)
        .with_config(config)
}

impl QuickActions for MidiClient {
    fn actions(&self) -> Vec<QuickAction> {
        let snap = self.content_state().lock_recover();
        let first_port = snap.output_ports.first().map(|p| p.name.clone());
        drop(snap);

        let enabled = first_port.is_some();
        let preset = |kind: OutMessageKind, overrides: Vec<(&str, Variant)>| -> SubActionConfig {
            let port = first_port
                .clone()
                .map(|name| (send::PORT, Variant::String(name)));
            let kind = (
                send::MESSAGE_KIND,
                Variant::String(kind.wire_name().to_owned()),
            );
            port.into_iter()
                .chain([kind])
                .chain(overrides)
                .map(|(key, value)| (key.to_owned(), value))
                .collect()
        };

        vec![
            send_action(
                labels::SEND_NOTE_ON,
                "music",
                enabled,
                preset(OutMessageKind::NoteOn, Vec::new()),
            ),
            send_action(
                labels::SEND_NOTE_OFF,
                "music-off",
                enabled,
                preset(
                    OutMessageKind::NoteOff,
                    vec![(send::VELOCITY, Variant::Int(RELEASE_VELOCITY))],
                ),
            ),
            send_action(
                labels::SEND_CC,
                "sliders",
                enabled,
                preset(
                    OutMessageKind::ControlChange,
                    vec![
                        (send::CONTROLLER, Variant::Int(CHANNEL_VOLUME_CONTROLLER)),
                        (send::VALUE, Variant::Int(DATA_BYTE_MAX)),
                    ],
                ),
            ),
            send_action(
                labels::SEND_RAW,
                "code",
                enabled,
                preset(OutMessageKind::Raw, vec![(send::RAW_BYTES, raw_note_on())]),
            ),
        ]
    }
}
#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use rstest::rstest;

    use forge_platform_core::QuickActions;
    use forge_registry::{RunContext, SubActionRunner};
    use forge_types::{ArgStack, EventId, SubActionOutcome, UserText};

    use super::*;
    use crate::client::MidiClient;
    use crate::error::MidiError;
    use crate::events::MidiOutMessage;
    use crate::runners::MidiSendRunner;
    use crate::sink::MidiSink;
    use crate::testing::{output_port, stopped_client};

    #[derive(Default)]
    struct RecordingSink {
        sent: Mutex<Vec<(String, MidiOutMessage)>>,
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

    async fn sent_by(config: &SubActionConfig) -> Vec<(String, MidiOutMessage)> {
        let sink = Arc::new(RecordingSink::default());
        let runner = MidiSendRunner::new(Arc::clone(&sink) as Arc<dyn MidiSink>);
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        let (telemetry, _) = runner.execute(config, &ctx).await;
        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        sink.sent.lock().unwrap().clone()
    }

    async fn client_with_outputs(outputs: &[&str]) -> Arc<MidiClient> {
        let c = stopped_client().await;
        c.content_state().lock().unwrap().output_ports =
            outputs.iter().copied().map(output_port).collect();
        c
    }

    mod actions {
        use super::*;

        #[rstest]
        #[case::no_output_port(&[], false)]
        #[case::output_port_registered(&["Synth"], true)]
        #[tokio::test]
        async fn enabled_follows_output_ports(#[case] outputs: &[&str], #[case] enabled: bool) {
            let states: Vec<bool> = client_with_outputs(outputs)
                .await
                .actions()
                .iter()
                .map(|a| a.enabled)
                .collect();
            assert_eq!(states, vec![enabled; states.len()]);
        }

        #[rstest]
        #[case::note_on(labels::SEND_NOTE_ON, MidiOutMessage::NoteOn { note: 60, velocity: 127, channel: 0 })]
        #[case::note_off(labels::SEND_NOTE_OFF, MidiOutMessage::NoteOff { note: 60, velocity: 0, channel: 0 })]
        #[case::control_change(labels::SEND_CC, MidiOutMessage::ControlChange { controller: 7, value: 127, channel: 0 })]
        #[case::raw(labels::SEND_RAW, MidiOutMessage::Raw(vec![0x90, 60, 127]))]
        #[tokio::test]
        async fn template_sends_message_to_first_output_port(
            #[case] label: MessageCode,
            #[case] expected: MidiOutMessage,
        ) {
            let actions = client_with_outputs(&["Synth"]).await.actions();
            let action = actions
                .iter()
                .find(|a| a.label == UserText::from(label.clone()))
                .unwrap();

            assert_eq!(
                sent_by(&action.subaction_template.config).await,
                vec![("Synth".to_owned(), expected)]
            );
        }

        #[tokio::test]
        async fn templates_validate_when_port_exists() {
            let runner = MidiSendRunner::new(Arc::new(RecordingSink::default()));
            let problems: BTreeMap<String, String> = client_with_outputs(&["Synth"])
                .await
                .actions()
                .into_iter()
                .filter_map(|action| {
                    let error = runner
                        .validate_config(&action.subaction_template.config)
                        .err()?;
                    Some((action.label.code_or_text(), error.to_string()))
                })
                .collect();

            assert!(problems.is_empty(), "{problems:?}");
        }
    }

    mod content_codes {
        use super::*;
        use crate::vocabulary::messages::MIDI_MESSAGES;
        use forge_platform_core::BuiltinContent;
        use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

        #[rstest]
        #[case::no_output_port(&[])]
        #[case::output_port_registered(&["Synth"])]
        #[tokio::test]
        async fn are_catalogued(#[case] outputs: &[&str]) {
            let client = client_with_outputs(outputs).await;
            let emitted = emitted_codes(&serde_json::json!((client.actions(), client.sections())));

            assert!(!emitted.is_empty());
            assert_eq!(
                uncatalogued(&emitted, &[MIDI_MESSAGES, forge_types::COMMON_MESSAGES]),
                Vec::<String>::new()
            );
        }
    }
}
