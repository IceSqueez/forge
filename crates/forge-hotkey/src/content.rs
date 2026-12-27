use forge_platform_core::{BuiltinContent, CollectionRevisions, DetailSection};

use crate::client::HotkeyClient;

impl BuiltinContent for HotkeyClient {
    fn sections(&self) -> Vec<DetailSection> {
        Vec::new()
    }

    fn content_revisions(&self) -> Option<CollectionRevisions> {
        None
    }
}

#[cfg(test)]
mod tests {
    use forge_platform_core::{BuiltinContent, DetailSection};

    use crate::client::HotkeyClient;
    use crate::combo::HotkeyCombo;

    #[tokio::test]
    async fn registered_hotkey_appears_in_left_list() {
        let c = HotkeyClient::new_for_test(crate::backend::BackendTier::Native);
        let combo = HotkeyCombo::parse("Ctrl+H").unwrap();
        c.register(combo).await.unwrap();
        let content: &dyn BuiltinContent = &*c;
        let sections = content.sections();
        let DetailSection::TwoColumnLists { left, .. } = &sections[0] else {
            unreachable!("section 0 must be TwoColumnLists");
        };
        let listed = left
            .items
            .iter()
            .find(|item| item.name == "Ctrl+H")
            .expect("the registered combo is listed");
        assert!(listed.name_is_identifier);
    }

    #[test]
    fn every_code_the_client_shows_is_catalogued_in_both_languages() {
        use crate::vocabulary::messages::HOTKEY_MESSAGES;
        use forge_platform_core::QuickActions;
        use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

        let client = HotkeyClient::new_for_test(crate::backend::BackendTier::Unavailable);
        let emitted = emitted_codes(&serde_json::json!((client.actions(), client.sections())));

        assert!(!emitted.is_empty());
        assert_eq!(
            uncatalogued(&emitted, &[HOTKEY_MESSAGES, forge_types::COMMON_MESSAGES]),
            Vec::<String>::new()
        );
    }
}
