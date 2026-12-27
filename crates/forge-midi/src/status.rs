use forge_types::{IntegrationId, RecoverMutex, UserText};
use std::sync::atomic::Ordering;
use std::time::Duration;

use forge_events::ConnectionState;
use forge_platform_core::{BuiltinStatus, CapabilityFlags, CredentialState, HeaderAction};

use crate::client::MidiClient;

impl BuiltinStatus for MidiClient {
    fn id(&self) -> &IntegrationId {
        self.integration_id()
    }

    fn display_name(&self) -> &str {
        "MIDI"
    }

    fn version(&self) -> Option<String> {
        None
    }

    fn connection(&self) -> ConnectionState {
        if !self.enabled().load(Ordering::Relaxed) {
            return ConnectionState::Disconnected;
        }
        let snap = self.content_state().lock_recover();
        if snap.input_ports.is_empty() && snap.output_ports.is_empty() {
            ConnectionState::Disconnected
        } else {
            ConnectionState::Connected
        }
    }

    fn uptime(&self) -> Option<Duration> {
        None
    }

    fn endpoint(&self) -> Option<UserText> {
        None
    }

    fn capability_flags(&self) -> CapabilityFlags {
        CapabilityFlags {
            limited: false,
            label: None,
        }
    }

    fn activity_count(&self) -> Option<usize> {
        let snap = self.content_state().lock_recover();
        Some(snap.input_ports.len())
    }

    fn header_actions(&self) -> Vec<HeaderAction> {
        vec![]
    }

    fn credential_state(&self) -> CredentialState {
        CredentialState::Valid
    }

    fn status_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{input_port, stopped_client};

    mod connection {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::input_enabled(true, ConnectionState::Connected)]
        #[case::input_disabled(false, ConnectionState::Disconnected)]
        #[tokio::test]
        async fn follows_input_switch_with_open_port(
            #[case] enabled: bool,
            #[case] expected: ConnectionState,
        ) {
            let client = stopped_client().await;
            client.content_state().lock_recover().input_ports = vec![input_port("Piano")];
            client.enabled().store(enabled, Ordering::Relaxed);

            let status: &dyn BuiltinStatus = &*client;
            assert_eq!(status.connection(), expected);
        }
    }
}
