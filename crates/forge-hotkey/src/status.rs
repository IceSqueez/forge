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
    use std::sync::Arc;

    use forge_events::ConnectionState;
    use forge_platform_core::{BuiltinStatus, HeaderAction};

    use crate::backend::tests::MockPortalBackend;
    use crate::client::HotkeyClient;
    use crate::client::tests::{noop_publisher, start_supervised};
    use crate::combo::HotkeyCombo;

    async fn supervised_with_combo() -> (
        Arc<HotkeyClient>,
        tokio::sync::mpsc::Sender<crate::backend::HotkeyFiredEvent>,
    ) {
        let (backend, fired) = MockPortalBackend::new();
        let client = start_supervised(backend, noop_publisher());
        client
            .register(HotkeyCombo::parse("Ctrl+G").unwrap())
            .await
            .unwrap();
        (client, fired)
    }

    fn set_session_lost(client: &HotkeyClient, lost: Option<&str>) {
        client.health.state.lock().unwrap().backend_session_lost = lost.map(str::to_owned);
    }

    mod connection {
        use super::*;

        #[tokio::test]
        async fn is_connected_after_register() {
            let (backend, _tx) = crate::backend::tests::MockPortalBackend::new();
            let client = crate::client::tests::start_supervised(
                backend,
                crate::client::tests::noop_publisher(),
            );
            client
                .register(HotkeyCombo::parse("Ctrl+G").unwrap())
                .await
                .unwrap();

            assert_eq!(
                (&*client as &dyn BuiltinStatus).connection(),
                ConnectionState::Connected
            );
        }

        #[tokio::test]
        async fn is_disconnected_while_engine_is_disabled() {
            let (client, _fired) = supervised_with_combo().await;

            client.disable().await.unwrap();

            assert_eq!(
                (&*client as &dyn BuiltinStatus).connection(),
                ConnectionState::Disconnected
            );
        }

        #[tokio::test]
        async fn is_connected_again_after_enable() {
            let (client, _fired) = supervised_with_combo().await;
            client.disable().await.unwrap();

            client.enable().await.unwrap();

            assert_eq!(
                (&*client as &dyn BuiltinStatus).connection(),
                ConnectionState::Connected
            );
        }

        #[tokio::test]
        async fn is_disconnected_while_session_is_lost() {
            let (client, _fired) = supervised_with_combo().await;

            set_session_lost(&client, Some("portal gone"));

            assert_eq!(
                (&*client as &dyn BuiltinStatus).connection(),
                ConnectionState::Disconnected
            );
        }

        #[tokio::test]
        async fn is_connected_again_after_session_restore() {
            let (client, _fired) = supervised_with_combo().await;
            set_session_lost(&client, Some("portal gone"));

            set_session_lost(&client, None);

            assert_eq!(
                (&*client as &dyn BuiltinStatus).connection(),
                ConnectionState::Connected
            );
        }
    }

    mod header_actions {
        use super::*;

        #[tokio::test]
        async fn offer_disconnect_while_enabled() {
            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());

            assert_eq!(
                (&*client as &dyn BuiltinStatus).header_actions(),
                vec![HeaderAction::Disconnect]
            );
        }

        #[tokio::test]
        async fn offer_reconnect_while_disabled() {
            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());

            client.disable().await.unwrap();

            assert_eq!(
                (&*client as &dyn BuiltinStatus).header_actions(),
                vec![HeaderAction::Reconnect]
            );
        }

        #[tokio::test]
        async fn offer_disconnect_again_after_enable() {
            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());
            client.disable().await.unwrap();

            client.enable().await.unwrap();

            assert_eq!(
                (&*client as &dyn BuiltinStatus).header_actions(),
                vec![HeaderAction::Disconnect]
            );
        }
    }
}
