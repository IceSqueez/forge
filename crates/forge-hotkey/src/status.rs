use std::time::Duration;

use forge_events::ConnectionState;
use forge_platform_core::{BuiltinStatus, CapabilityFlags, CredentialState, HeaderAction};
use forge_types::{IntegrationId, UserText, VerbatimText};

use crate::client::HotkeyClient;

impl BuiltinStatus for HotkeyClient {
    fn id(&self) -> &IntegrationId {
        &self.id
    }

    fn display_name(&self) -> &str {
        crate::integration::HOTKEY_INTEGRATION.brand_name
    }

    fn version(&self) -> Option<String> {
        None
    }

    fn connection(&self) -> ConnectionState {
        self.view().connection()
    }

    fn uptime(&self) -> Option<Duration> {
        None
    }

    fn endpoint(&self) -> Option<UserText> {
        Some(VerbatimText::new(self.config.app_name.as_str()).into())
    }

    fn capability_flags(&self) -> CapabilityFlags {
        CapabilityFlags {
            limited: false,
            label: None,
        }
    }

    fn activity_count(&self) -> Option<usize> {
        Some(self.registered_count())
    }

    fn header_actions(&self) -> Vec<HeaderAction> {
        if self.is_enabled() {
            vec![HeaderAction::Disconnect]
        } else {
            vec![HeaderAction::Reconnect]
        }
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
    use forge_events::ConnectionState;
    use forge_platform_core::{BuiltinStatus, HeaderAction};

    use crate::backend::tests::MockPortalBackend;
    use crate::client::HotkeyClient;
    use crate::client::tests::{noop_publisher, start_supervised};
    use crate::combo::HotkeyCombo;

    #[tokio::test]
    async fn connection_connected_after_register() {
        let c = HotkeyClient::new_for_test(crate::backend::BackendTier::Native);
        let s: &dyn BuiltinStatus = &*c;
        c.register(HotkeyCombo::parse("Ctrl+G").unwrap())
            .await
            .unwrap();
        assert_eq!(s.connection(), ConnectionState::Connected);
    }

    #[tokio::test]
    async fn connection_reports_disconnected_while_the_engine_is_disabled() {
        let (backend, _tx) = MockPortalBackend::new();
        let client = start_supervised(backend, noop_publisher());
        client
            .register(HotkeyCombo::parse("Ctrl+G").unwrap())
            .await
            .unwrap();
        let status: &dyn BuiltinStatus = &*client;

        client.disable().await.unwrap();
        assert_eq!(status.connection(), ConnectionState::Disconnected);

        client.enable().await.unwrap();
        assert_eq!(status.connection(), ConnectionState::Connected);
    }

    #[tokio::test]
    async fn connection_reports_disconnected_while_the_backend_session_is_lost() {
        let (backend, _tx) = MockPortalBackend::new();
        let client = start_supervised(backend, noop_publisher());
        client
            .register(HotkeyCombo::parse("Ctrl+G").unwrap())
            .await
            .unwrap();
        let status: &dyn BuiltinStatus = &*client;
        let set_lost = |lost: Option<String>| {
            client.health.state.lock().unwrap().backend_session_lost = lost;
        };

        set_lost(Some("portal gone".to_owned()));
        assert_eq!(status.connection(), ConnectionState::Disconnected);

        set_lost(None);
        assert_eq!(status.connection(), ConnectionState::Connected);
    }

    #[tokio::test]
    async fn the_header_offers_the_action_that_reverses_the_current_engine_state() {
        let (backend, _tx) = MockPortalBackend::new();
        let client = start_supervised(backend, noop_publisher());
        let status: &dyn BuiltinStatus = &*client;
        assert_eq!(status.header_actions(), vec![HeaderAction::Disconnect]);

        client.disable().await.unwrap();
        assert_eq!(status.header_actions(), vec![HeaderAction::Reconnect]);

        client.enable().await.unwrap();
        assert_eq!(status.header_actions(), vec![HeaderAction::Disconnect]);
    }
}
