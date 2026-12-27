use async_trait::async_trait;
use forge_platform_core::{BuiltinControl, ControlFailure, ControlOutcome};

use crate::client::HotkeyClient;

#[async_trait]
impl BuiltinControl for HotkeyClient {
    async fn reconnect(&self) -> ControlOutcome {
        self.enable()
            .await
            .map(|_refused_combos| ())
            .map_err(|_| ControlFailure::Transport)
    }

    async fn disconnect(&self) -> ControlOutcome {
        self.disable().await.map_err(|_| ControlFailure::Transport)
    }

    async fn refresh_token(&self) -> ControlOutcome {
        Err(ControlFailure::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::backend::tests::MockPortalBackend;
    use crate::client::tests::{noop_publisher, start_supervised};
    use crate::combo::HotkeyCombo;

    mod disconnect {
        use super::*;

        #[tokio::test]
        async fn disables_engine() {
            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());
            let control: &dyn BuiltinControl = &*client;

            control.disconnect().await.unwrap();

            assert!(!client.is_enabled());
        }
    }

    mod reconnect {
        use super::*;

        #[tokio::test]
        async fn re_enables_engine() {
            let (backend, _tx) = MockPortalBackend::new();
            let client = start_supervised(backend, noop_publisher());
            let control: &dyn BuiltinControl = &*client;
            control.disconnect().await.unwrap();

            control.reconnect().await.unwrap();

            assert!(client.is_enabled());
        }

        #[tokio::test]
        async fn succeeds_when_one_combo_is_refused() {
            let (backend, _tx) = MockPortalBackend::new();
            let refuse = Arc::clone(&backend.fail_on);
            let client = start_supervised(backend, noop_publisher());
            client
                .register(HotkeyCombo::parse("Alt+X").unwrap())
                .await
                .unwrap();
            client
                .register(HotkeyCombo::parse("Ctrl+F1").unwrap())
                .await
                .unwrap();
            let control: &dyn BuiltinControl = &*client;
            control.disconnect().await.unwrap();
            refuse.lock().unwrap().insert("Alt+X".to_owned());

            assert_eq!(
                (control.reconnect().await, client.is_enabled()),
                (Ok(()), true)
            );
        }
    }

    mod without_supervisor {
        use super::*;

        fn unsupervised() -> Arc<crate::client::HotkeyClient> {
            crate::client::HotkeyClient::new_for_test(crate::backend::BackendTier::Unavailable)
        }

        #[tokio::test]
        async fn disconnect_fails_transport() {
            let client = unsupervised();

            assert_eq!(
                (&*client as &dyn BuiltinControl).disconnect().await,
                Err(ControlFailure::Transport)
            );
        }

        #[tokio::test]
        async fn reconnect_fails_transport() {
            let client = unsupervised();

            assert_eq!(
                (&*client as &dyn BuiltinControl).reconnect().await,
                Err(ControlFailure::Transport)
            );
        }
    }
}
