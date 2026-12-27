use forge_types::{IntegrationId, RecoverMutex, UserText};
use std::time::Duration;

use forge_events::ConnectionState;
use forge_platform_core::{BuiltinStatus, CapabilityFlags, CredentialState, HeaderAction};

use crate::client::DiscordClient;
use crate::vocabulary::labels;

impl BuiltinStatus for DiscordClient {
    fn id(&self) -> &IntegrationId {
        self.integration_id()
    }

    fn display_name(&self) -> &str {
        "Discord"
    }

    fn version(&self) -> Option<String> {
        None
    }

    fn connection(&self) -> ConnectionState {
        ConnectionState::Connected
    }

    fn uptime(&self) -> Option<Duration> {
        None
    }

    fn endpoint(&self) -> Option<UserText> {
        None
    }

    fn capability_flags(&self) -> CapabilityFlags {
        let unbound = !self.has_webhooks();
        CapabilityFlags {
            limited: unbound,
            label: unbound.then(|| labels::NO_CHANNEL_BOUND.into()),
        }
    }

    fn activity_count(&self) -> Option<usize> {
        let snap = self.content_state().lock_recover();
        (!snap.registry.is_empty()).then_some(snap.registry.len())
    }

    fn header_actions(&self) -> Vec<HeaderAction> {
        Vec::new()
    }

    fn credential_state(&self) -> CredentialState {
        CredentialState::Valid
    }

    fn status_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        Some(self.status_signal().subscribe())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_events::ConnectionState;
    use forge_platform_core::{BuiltinStatus, CapabilityFlags};
    use forge_storage::test_support::MemoryCredentials;
    use rstest::rstest;

    use crate::client::DiscordClient;
    use crate::vocabulary::labels;

    const URL: &str = "https://discord.com/api/webhooks/1/token";

    fn unbound() -> CapabilityFlags {
        CapabilityFlags {
            limited: true,
            label: Some(labels::NO_CHANNEL_BOUND.into()),
        }
    }

    fn bound() -> CapabilityFlags {
        CapabilityFlags {
            limited: false,
            label: None,
        }
    }

    async fn listed_with(webhooks: &[&str]) -> Arc<DiscordClient> {
        let creds = Arc::new(MemoryCredentials::default());
        for name in webhooks {
            creds.put(&format!("discord:{name}"), "{}");
        }
        let client = DiscordClient::new_for_test(creds);
        client.list_webhooks().await.unwrap();
        client
    }

    async fn moved(revisions: &mut forge_platform_core::CollectionRevisions) -> bool {
        tokio::select! {
            biased;
            _ = revisions.changed() => true,
            () = std::future::ready(()) => false,
        }
    }

    mod without_webhooks {
        use super::*;

        #[tokio::test]
        async fn connection_stays_connected() {
            let client = listed_with(&[]).await;

            assert_eq!(client.connection(), ConnectionState::Connected);
        }

        #[tokio::test]
        async fn capability_reports_limited_with_add_binding_label() {
            let client = listed_with(&[]).await;

            assert_eq!(client.capability_flags(), unbound());
        }
    }

    mod webhook_list_change {
        use super::*;

        #[tokio::test]
        async fn startup_listing_signals_bound_status() {
            let creds = Arc::new(MemoryCredentials::default());
            creds.put("discord:stored", "{}");
            let client = DiscordClient::new_for_test(creds);
            let mut revisions = client.status_revisions().unwrap();

            client.list_webhooks().await.unwrap();

            assert_eq!(
                (moved(&mut revisions).await, client.capability_flags()),
                (true, bound())
            );
        }

        #[tokio::test]
        async fn first_saved_webhook_signals_bound_status() {
            let client = listed_with(&[]).await;
            let mut revisions = client.status_revisions().unwrap();

            client.save_webhook("alerts", URL).await.unwrap();

            assert_eq!(
                (moved(&mut revisions).await, client.capability_flags()),
                (true, bound())
            );
        }

        #[tokio::test]
        async fn deleting_one_of_two_webhooks_signals_bound_status() {
            let client = listed_with(&["alerts", "stored"]).await;
            let mut revisions = client.status_revisions().unwrap();

            client.delete_webhook("alerts").await.unwrap();

            assert_eq!(
                (moved(&mut revisions).await, client.capability_flags()),
                (true, bound())
            );
        }

        #[tokio::test]
        async fn deleting_last_webhook_signals_unbound_status() {
            let client = listed_with(&["stored"]).await;
            let mut revisions = client.status_revisions().unwrap();

            client.delete_webhook("stored").await.unwrap();

            assert_eq!(
                (moved(&mut revisions).await, client.capability_flags()),
                (true, unbound())
            );
        }
    }

    #[rstest]
    #[case::no_webhooks(&[], None)]
    #[case::two_webhooks(&["alerts", "clips"], Some(2))]
    #[tokio::test]
    async fn activity_count_shows_configured_webhooks(
        #[case] webhooks: &[&str],
        #[case] expected: Option<usize>,
    ) {
        let client = listed_with(webhooks).await;

        assert_eq!(client.activity_count(), expected);
    }
}
