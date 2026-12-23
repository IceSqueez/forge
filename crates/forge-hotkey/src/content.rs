use forge_platform_core::RowSpacing;
use forge_platform_core::{
    BuiltinContent, ContentList, ContentListItem, DetailSection, SectionIcon, TrailingToken,
};

use forge_types::{UserText, VerbatimText};

use crate::client::HotkeyClient;
use crate::vocabulary::{labels, messages};

impl BuiltinContent for HotkeyClient {
    fn sections(&self) -> Vec<DetailSection> {
        let view = self.view();

        let hotkey_items: Vec<ContentListItem> = view
            .registered
            .iter()
            .map(|combo| ContentListItem {
                icon: SectionIcon::new("keyboard"),
                icon_tint: None,
                name: combo.as_str().to_owned(),
                name_is_identifier: true,
                active: true,
                active_label: Some(labels::ACTIVE.into()),
                trailing: vec![],
                enabled: true,
                on_click: None,
            })
            .collect();

        let hotkey_count: UserText = VerbatimText::new(hotkey_items.len().to_string()).into();

        let trigger_items: Vec<ContentListItem> = view
            .recent_triggers
            .iter()
            .map(|record| ContentListItem {
                icon: SectionIcon::new("bolt"),
                icon_tint: None,
                name: record.combo.clone(),
                name_is_identifier: true,
                active: true,
                active_label: None,
                trailing: vec![TrailingToken::Label(
                    messages::recent_trigger_time(record.at).into(),
                )],
                enabled: true,
                on_click: None,
            })
            .collect();

        let trigger_count: UserText = VerbatimText::new(trigger_items.len().to_string()).into();

        vec![DetailSection::TwoColumnLists {
            left: Box::new(ContentList {
                title: labels::REGISTERED_HOTKEYS.into(),
                icon: SectionIcon::new("keyboard"),
                icon_tint: None,
                inline_label: None,
                count_label: Some(hotkey_count),
                visible_rows: None,
                row_spacing: RowSpacing::Standard,
                refreshable: false,
                items: hotkey_items.into(),
                footer: None,
            }),
            right: Box::new(ContentList {
                title: labels::RECENT_TRIGGERS.into(),
                icon: SectionIcon::new("bolt"),
                icon_tint: None,
                inline_label: None,
                count_label: Some(trigger_count),
                visible_rows: None,
                row_spacing: RowSpacing::Standard,
                refreshable: false,
                items: trigger_items.into(),
                footer: None,
            }),
        }]
    }

    fn content_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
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
