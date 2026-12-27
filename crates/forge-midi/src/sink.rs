use forge_types::LiveSlot;
use std::sync::Arc;

use async_trait::async_trait;

use crate::client::MidiClient;
use crate::error::MidiError;
use crate::events::MidiOutMessage;

#[async_trait]
pub trait MidiSink: Send + Sync {
    async fn send_output(&self, port_name: &str, message: &MidiOutMessage)
    -> Result<(), MidiError>;
}

#[async_trait]
impl MidiSink for MidiClient {
    async fn send_output(
        &self,
        port_name: &str,
        message: &MidiOutMessage,
    ) -> Result<(), MidiError> {
        self.send_output(port_name, message).await
    }
}

#[derive(Default)]
pub struct SwitchableMidiSink {
    live: LiveSlot<MidiClient>,
}

impl SwitchableMidiSink {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn install(&self, client: Arc<MidiClient>) {
        self.live.install(client);
    }

    pub fn take(&self) -> Option<Arc<MidiClient>> {
        self.live.take()
    }

    pub fn live(&self) -> Option<Arc<MidiClient>> {
        self.live.current()
    }
}

#[async_trait]
impl MidiSink for SwitchableMidiSink {
    async fn send_output(
        &self,
        port_name: &str,
        message: &MidiOutMessage,
    ) -> Result<(), MidiError> {
        let client = self.live().ok_or(MidiError::SupervisorUnavailable)?;
        client.send_output(port_name, message).await
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) struct NoopSink;

    #[async_trait]
    impl MidiSink for NoopSink {
        async fn send_output(
            &self,
            _port_name: &str,
            _message: &MidiOutMessage,
        ) -> Result<(), MidiError> {
            Ok(())
        }
    }

    mod switchable_sink {
        use super::*;
        use crate::backend::MidiBackend;
        use crate::testing::{MockMidiBackend, output_port};
        use forge_events::test_support::NullPublisher;

        fn note() -> MidiOutMessage {
            MidiOutMessage::NoteOn {
                note: 60,
                velocity: 100,
                channel: 0,
            }
        }

        fn backend() -> Arc<MockMidiBackend> {
            Arc::new(MockMidiBackend::new(vec![], vec![output_port("Out")]))
        }

        fn install(sink: &SwitchableMidiSink, backend: &Arc<MockMidiBackend>) {
            sink.install(MidiClient::start(
                Arc::new(NullPublisher),
                Arc::clone(backend) as Arc<dyn MidiBackend>,
            ));
        }

        #[tokio::test]
        async fn reports_supervisor_unavailable_before_install() {
            let sink = SwitchableMidiSink::new();
            let result = sink.send_output("Out", &note()).await;
            assert!(matches!(result, Err(MidiError::SupervisorUnavailable)));
        }

        #[tokio::test]
        async fn reaches_installed_engine() {
            let backend = backend();
            let sink = SwitchableMidiSink::new();
            install(&sink, &backend);

            sink.send_output("Out", &note()).await.unwrap();

            assert_eq!(backend.sent_outputs().len(), 1);
        }

        #[tokio::test]
        async fn reports_supervisor_unavailable_after_take() {
            let backend = backend();
            let sink = SwitchableMidiSink::new();
            install(&sink, &backend);
            assert!(sink.take().is_some());

            let result = sink.send_output("Out", &note()).await;

            assert!(matches!(result, Err(MidiError::SupervisorUnavailable)));
        }
    }
}
