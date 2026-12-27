use forge_platform_core::{CollectionId, QuickAction, QuickActionAccent, QuickActions};
use forge_types::{MessageCode, RecoverMutex, SubActionConfig, Variant};

use crate::client::DiscordClient;
use crate::vocabulary::collection_keys::WEBHOOKS_COLLECTION;
use crate::vocabulary::{config_keys, labels, sub_action_ids};

fn webhook_action(
    label: MessageCode,
    icon: &str,
    enabled: bool,
    kind_id: &str,
    config: SubActionConfig,
) -> QuickAction {
    QuickAction::new(label, icon, QuickActionAccent::Brand, kind_id)
        .enabled_if(enabled)
        .with_config(config)
}

impl QuickActions for DiscordClient {
    fn actions(&self) -> Vec<QuickAction> {
        let first_webhook = self
            .content_state()
            .lock_recover()
            .registry
            .first()
            .cloned();
        let enabled = first_webhook.is_some();
        let preset: SubActionConfig = first_webhook
            .into_iter()
            .map(|name| (config_keys::WEBHOOK_NAME.to_owned(), Variant::String(name)))
            .collect();

        vec![
            QuickAction {
                collection: Some(CollectionId::new(WEBHOOKS_COLLECTION)),
                ..QuickAction::new(
                    labels::CHANNEL_BINDINGS,
                    "webhook",
                    QuickActionAccent::Brand,
                    "",
                )
                .enabled_if(true)
            },
            webhook_action(
                labels::POST_TEXT,
                "message",
                enabled,
                sub_action_ids::WEBHOOK_SEND_MESSAGE,
                preset.clone(),
            ),
            webhook_action(
                labels::POST_EMBED,
                "layout-cards",
                enabled,
                sub_action_ids::WEBHOOK_SEND_EMBED,
                preset.clone(),
            ),
            webhook_action(
                labels::EDIT_MESSAGE,
                "pencil",
                enabled,
                sub_action_ids::WEBHOOK_UPDATE_MESSAGE,
                preset,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_platform_core::QuickActions;
    use rstest::rstest;

    use super::*;
    use crate::client::DiscordClient;

    fn client_with(webhooks: &[&str]) -> Arc<DiscordClient> {
        let client = DiscordClient::new_for_test(Arc::new(
            forge_storage::test_support::MemoryCredentials::default(),
        ));
        {
            let mut snap = client.content_state().lock().unwrap();
            for name in webhooks {
                snap.registry.insert(name);
            }
        }
        client
    }

    mod actions {
        use super::*;

        #[test]
        fn send_actions_are_disabled_without_webhooks() {
            let enabled_sends: Vec<String> = client_with(&[])
                .actions()
                .into_iter()
                .filter(|action| action.collection.is_none() && action.enabled)
                .map(|action| action.label.code_or_text())
                .collect();

            assert_eq!(enabled_sends, Vec::<String>::new());
        }

        #[test]
        fn webhook_collection_opens_without_webhooks() {
            let collection_enabled = client_with(&[])
                .actions()
                .into_iter()
                .find(|action| action.collection == Some(CollectionId::new(WEBHOOKS_COLLECTION)))
                .map(|action| action.enabled);

            assert_eq!(collection_enabled, Some(true));
        }

        #[test]
        fn all_are_enabled_with_registered_webhook() {
            let disabled: Vec<String> = client_with(&["alerts"])
                .actions()
                .into_iter()
                .filter(|action| !action.enabled)
                .map(|action| action.label.code_or_text())
                .collect();

            assert_eq!(disabled, Vec::<String>::new());
        }
    }

    mod content_codes {
        use forge_platform_core::BuiltinContent;
        use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

        use super::*;
        use crate::vocabulary::messages::DISCORD_MESSAGES;

        #[rstest]
        #[case::no_webhooks(&[])]
        #[case::with_webhook(&["alerts"])]
        fn are_catalogued(#[case] webhooks: &[&str]) {
            let client = client_with(webhooks);
            let emitted = emitted_codes(&serde_json::json!((client.actions(), client.sections())));

            assert_eq!(
                (
                    emitted.is_empty(),
                    uncatalogued(&emitted, &[DISCORD_MESSAGES, forge_types::COMMON_MESSAGES])
                ),
                (false, Vec::<String>::new())
            );
        }
    }
}
