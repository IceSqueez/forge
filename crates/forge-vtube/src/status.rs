use std::time::Duration;

use forge_events::ConnectionState;
use forge_platform_core::{
    BuiltinStatus, CapabilityFlags, CollectionRevisions, CredentialState, HeaderAction,
};
use forge_types::{IntegrationId, MessageRef, RecoverRwLock, UserText, VerbatimText};

use crate::client::VTubeClient;
use crate::vocabulary::messages;

fn credential_state_after(failure: Option<&MessageRef>) -> CredentialState {
    let Some(failure) = failure else {
        return CredentialState::Valid;
    };
    if *failure == messages::token_rejected() {
        CredentialState::Rejected
    } else if *failure == messages::access_denied() || *failure == messages::approval_timeout() {
        CredentialState::ReauthRequired
    } else {
        CredentialState::Valid
    }
}

impl BuiltinStatus for VTubeClient {
    fn id(&self) -> &IntegrationId {
        &self.vtube_id
    }

    fn display_name(&self) -> &str {
        "VTube Studio"
    }

    fn version(&self) -> Option<String> {
        self.vtube_version.get().cloned()
    }

    fn connection(&self) -> ConnectionState {
        self.connection_state()
    }

    fn connect_failure(&self) -> Option<MessageRef> {
        self.last_failure.read_recover().clone()
    }

    fn uptime(&self) -> Option<Duration> {
        self.connected_at.read_recover().map(|at| at.elapsed())
    }

    fn endpoint(&self) -> Option<UserText> {
        Some(VerbatimText::new(self.config.endpoint.as_str()).into())
    }

    fn capability_flags(&self) -> CapabilityFlags {
        CapabilityFlags {
            limited: false,
            label: None,
        }
    }

    fn header_actions(&self) -> Vec<HeaderAction> {
        vec![
            HeaderAction::Reconnect,
            HeaderAction::Disconnect,
            HeaderAction::Settings,
        ]
    }

    fn credential_state(&self) -> CredentialState {
        credential_state_after(self.last_failure.read_recover().as_ref())
    }

    fn status_revisions(&self) -> Option<CollectionRevisions> {
        Some(self.state.status_revisions())
    }
}

#[cfg(test)]
mod tests {
    use forge_events::ConnectionState;
    use forge_platform_core::{BuiltinStatus, CredentialState};
    use rstest::rstest;

    use super::credential_state_after;
    use crate::client::VTubeClient;
    use crate::vocabulary::messages;
    use forge_types::MessageRef;

    #[rstest]
    #[case::no_failure(None, CredentialState::Valid)]
    #[case::unreachable(Some(messages::unreachable()), CredentialState::Valid)]
    #[case::token_rejected(Some(messages::token_rejected()), CredentialState::Rejected)]
    #[case::access_denied(Some(messages::access_denied()), CredentialState::ReauthRequired)]
    #[case::approval_timeout(Some(messages::approval_timeout()), CredentialState::ReauthRequired)]
    fn credential_state_follows_last_failure(
        #[case] failure: Option<MessageRef>,
        #[case] expected: CredentialState,
    ) {
        assert_eq!(credential_state_after(failure.as_ref()), expected);
    }

    mod builtin_status {
        use super::*;

        #[test]
        fn uptime_is_none_when_disconnected() {
            let client = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
            let status: &dyn BuiltinStatus = &client;
            assert!(status.uptime().is_none());
        }

        #[test]
        fn connection_change_moves_status_revision() {
            let client = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
            let status: &dyn BuiltinStatus = &client;
            let mut revisions = status
                .status_revisions()
                .expect("vtube declares a status signal");

            client.state.store(ConnectionState::Connected);

            assert!(futures_util::FutureExt::now_or_never(revisions.changed()).is_some());
        }
    }
}
