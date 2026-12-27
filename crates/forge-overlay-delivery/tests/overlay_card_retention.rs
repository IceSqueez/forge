#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use crate::support;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_overlay::config::{HEADLINE, SPEECH, SUBLINE, TEXT_COLOR};
use forge_overlay_delivery::{
    OverlayFrameSink, OverlayReceivers, OverlayServiceHandle, OverlayServiceParts,
};
use forge_storage::test_support::MemorySettings;
use forge_storage::{MockOverlayRepo, OverlayConfig, OverlayId, OverlayRepo, SettingsRepo};
use forge_types::Variant;

const CARD_KIND: &str = forge_overlay::kinds::card::KIND_ID;
const OVERLAY: &str = "panel";

type Retained = Arc<Mutex<Vec<OverlayConfig>>>;

struct NoPages;

#[async_trait]
impl OverlayFrameSink for NoPages {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        _: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        OverlayReceivers::default()
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

struct Rig {
    service: OverlayServiceHandle,
    retained: Retained,
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn one(key: &str, value: &str) -> OverlayConfig {
    OverlayConfig::from([(key.to_owned(), text(value))])
}

fn rig(stores: bool) -> Rig {
    let definition = support::overlay_definition(OVERLAY, CARD_KIND, OverlayConfig::new());
    let retained: Retained = Arc::default();

    let mut repo = MockOverlayRepo::new();
    repo.expect_get()
        .returning(move |_| Ok(Some(definition.clone())));
    repo.expect_update_config()
        .returning(move |_, _| Ok(stores));
    let writes = Arc::clone(&retained);
    repo.expect_set_retained_content()
        .returning(move |_, content| {
            writes.lock().unwrap().push(content.clone());
            Ok(())
        });

    let service = OverlayServiceHandle::new(OverlayServiceParts {
        default_root: std::path::PathBuf::new(),
        date_names: forge_bus::DateNamesHandle::default(),
        tasks: forge_net::TaskOwner::new(),
        repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
        settings: Arc::new(MemorySettings::new()) as Arc<dyn SettingsRepo>,
        kinds: support::builtin_kinds(),
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        frames: Arc::new(NoPages),
        media: None,
        speaker: None,
        latest: None,
    });
    Rig { service, retained }
}

impl Rig {
    async fn save(&self, config: &OverlayConfig) -> Vec<OverlayConfig> {
        self.service
            .update_config(&OverlayId::new(OVERLAY), config)
            .await
            .expect("a valid config saves");
        self.retained.lock().unwrap().clone()
    }
}

mod card_config_update {
    use super::*;

    #[tokio::test]
    async fn retains_edited_words_without_speech_as_opening_content() {
        let rig = rig(true);
        let mut edited = one(HEADLINE, "Starting soon");
        edited.insert(SPEECH.to_owned(), text("We start soon"));

        let retained = rig.save(&edited).await;

        let [content] = retained.as_slice() else {
            panic!("expected one retained write, got {retained:?}");
        };
        assert_eq!(
            (
                content.get(HEADLINE),
                content.get(SUBLINE),
                content.contains_key(SPEECH)
            ),
            (
                Some(&text("Starting soon")),
                Some(&text("Say hi in chat")),
                false
            )
        );
    }

    #[tokio::test]
    async fn style_edit_keeps_last_shown_content() {
        let rig = rig(true);

        let retained = rig.save(&one(TEXT_COLOR, "#ff8800")).await;

        assert!(
            retained.is_empty(),
            "a style edit replaced delivered content"
        );
    }

    #[tokio::test]
    async fn retains_nothing_when_store_refuses_config() {
        let rig = rig(false);

        let retained = rig.save(&one(HEADLINE, "Starting soon")).await;

        assert!(
            retained.is_empty(),
            "content was retained for a config that was never stored"
        );
    }
}
