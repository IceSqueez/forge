use forge_platform_core::{CollectionId, QuickAction, QuickActionAccent, QuickActions};
use forge_types::{MessageCode, RecoverMutex, SubActionConfig, Variant};

use crate::client::DiscordClient;
use crate::vocabulary::collection_keys::WEBHOOKS_COLLECTION;
use crate::vocabulary::{config_keys, labels, sub_action_ids};

const TEST_POST_CONTENT: &str = "forge test post";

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
        let preset = |overrides: Vec<(&str, Variant)>| -> SubActionConfig {
            first_webhook
                .clone()
                .map(|name| (config_keys::WEBHOOK_NAME, Variant::String(name)))
                .into_iter()
                .chain(overrides)
                .map(|(key, value)| (key.to_owned(), value))
                .collect()
        };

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
                preset(Vec::new()),
            ),
            webhook_action(
                labels::POST_EMBED,
                "layout-cards",
                enabled,
                sub_action_ids::WEBHOOK_SEND_EMBED,
                preset(Vec::new()),
            ),
            webhook_action(
                labels::EDIT_MESSAGE,
                "pencil",
                enabled,
                sub_action_ids::WEBHOOK_UPDATE_MESSAGE,
                preset(Vec::new()),
            ),
            webhook_action(
                labels::TEST_WEBHOOK,
                "send",
                enabled,
                sub_action_ids::WEBHOOK_SEND_MESSAGE,
                preset(vec![(
                    config_keys::CONTENT,
                    Variant::String(TEST_POST_CONTENT.to_owned()),
                )]),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_platform_core::QuickActions;

    use super::*;
    use crate::client::DiscordClient;
    use forge_types::UserText;

    #[test]
    fn send_actions_disabled_when_no_webhooks() {
        let c = DiscordClient::new_for_test(Arc::new(
            forge_storage::test_support::MemoryCredentials::default(),
        ));

        let enabled_sends: Vec<String> = c
            .actions()
            .into_iter()
            .filter(|action| action.collection.is_none() && action.enabled)
            .map(|action| action.label.code_or_text())
            .collect();

        assert_eq!(enabled_sends, Vec::<String>::new());
    }

    #[test]
    fn webhook_collection_opens_when_no_webhooks() {
        let c = DiscordClient::new_for_test(Arc::new(
            forge_storage::test_support::MemoryCredentials::default(),
        ));

        let collection_enabled = c
            .actions()
            .into_iter()
            .find(|action| action.collection == Some(CollectionId::new(WEBHOOKS_COLLECTION)))
            .map(|action| action.enabled);

        assert_eq!(collection_enabled, Some(true));
    }

    #[test]
    fn actions_enabled_after_webhook_registered() {
        let c = DiscordClient::new_for_test(Arc::new(
            forge_storage::test_support::MemoryCredentials::default(),
        ));
        {
            let mut snap = c.content_state().lock().unwrap();
            snap.registry.insert("alerts");
        }
        let actions = c.actions();
        for action in &actions {
            assert!(
                action.enabled,
                "{} must be enabled with webhooks",
                action.label.code_or_text()
            );
        }
    }

    #[test]
    fn test_webhook_template_is_a_post_ready_to_send_to_the_first_webhook() {
        use forge_registry::SubActionRunner;

        let c = DiscordClient::new_for_test(Arc::new(
            forge_storage::test_support::MemoryCredentials::default(),
        ));
        {
            let mut snap = c.content_state().lock().unwrap();
            snap.registry.insert("alerts");
        }
        let actions = c.actions();
        let template = &actions
            .iter()
            .find(|a| a.label == UserText::from(labels::TEST_WEBHOOK))
            .unwrap()
            .subaction_template;
        let runner = crate::runners::PostTextRunner::new(c.clone());

        assert_eq!(template.kind_id, runner.id());
        assert_eq!(
            template.config.get("webhook_name"),
            Some(&Variant::String("alerts".to_owned()))
        );
        assert!(runner.validate_config(&template.config).is_ok());
    }

    #[test]
    fn every_code_shown_with_and_without_webhooks_is_catalogued_in_both_languages() {
        use crate::vocabulary::messages::DISCORD_MESSAGES;
        use forge_platform_core::BuiltinContent;
        use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

        let bare = DiscordClient::new_for_test(Arc::new(
            forge_storage::test_support::MemoryCredentials::default(),
        ));
        let configured = DiscordClient::new_for_test(Arc::new(
            forge_storage::test_support::MemoryCredentials::default(),
        ));
        configured
            .content_state()
            .lock()
            .unwrap()
            .registry
            .insert("alerts");
        for client in [bare, configured] {
            let emitted = emitted_codes(&serde_json::json!((client.actions(), client.sections())));

            assert!(!emitted.is_empty());
            assert_eq!(
                uncatalogued(&emitted, &[DISCORD_MESSAGES, forge_types::COMMON_MESSAGES]),
                Vec::<String>::new()
            );
        }
    }
}
