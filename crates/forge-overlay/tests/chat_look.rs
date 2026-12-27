#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common;
use crate::common::{ALERT_KIND, BLOB_IDENTITY, CHAT_KIND, registry, sub_alert_instance};

use forge_overlay::config::{
    KICK_ICON, PLATFORM, PLATFORM_ICON_KEYS, ROW_WIDTH, ROW_WIDTH_FIT, ROW_WIDTH_FULL, TWITCH_ICON,
    YOUTUBE_ICON,
};
use forge_overlay::{
    OverlayConfig, OverlayMedia, PreviewComposition, config_document, effective_overlay_config,
    image_reference,
};
use forge_types::{NamesLanguage, PlatformId, Variant};
use rstest::rstest;
use serde_json::Value;

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn stored(entries: &[(&str, &str)]) -> OverlayConfig {
    entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), text(value)))
        .collect()
}

fn composition(kind_id: &str, config: &OverlayConfig) -> PreviewComposition {
    let reg = registry();
    let descriptor = reg.get(kind_id).expect("the kind ships in this build");
    descriptor.preview(
        &effective_overlay_config(descriptor, config),
        NamesLanguage::En,
    )
}

fn chat_page_config(config: OverlayConfig, media: OverlayMedia) -> Value {
    let reg = registry();
    let descriptor = reg.get(CHAT_KIND).expect("the chat kind ships");
    let mut instance = sub_alert_instance(CHAT_KIND);
    instance.config = config;
    instance.media = media;
    let document = config_document(&instance, descriptor).expect("the config document builds");
    let parsed: Value = serde_json::from_str(&document).expect("the document is valid JSON");
    parsed["config"].clone()
}

fn chat_assets() -> (&'static str, &'static str) {
    let reg = registry();
    let assets = reg
        .get(CHAT_KIND)
        .expect("the chat kind ships")
        .page_assets();
    (assets.behavior, assets.style)
}

mod preview {
    use super::*;

    #[rstest]
    #[case::chat_fit(CHAT_KIND, ROW_WIDTH_FIT, true)]
    #[case::chat_full(CHAT_KIND, ROW_WIDTH_FULL, false)]
    #[case::chat_unknown(CHAT_KIND, "a width a newer build offers", false)]
    #[case::chat_untouched(CHAT_KIND, "", false)]
    #[case::alert_fit(ALERT_KIND, ROW_WIDTH_FIT, false)]
    fn fit_rows(#[case] kind_id: &str, #[case] width: &str, #[case] expected: bool) {
        let stored = if width.is_empty() {
            OverlayConfig::new()
        } else {
            stored(&[(ROW_WIDTH, width)])
        };

        assert_eq!(composition(kind_id, &stored).fit_rows, expected);
    }

    fn with_icons(platform: &str, chosen: &[&str]) -> PreviewComposition {
        let picked = image_reference(BLOB_IDENTITY);
        let mut config = stored(&[(PLATFORM, platform)]);
        for key in chosen {
            config.insert((*key).to_owned(), text(&picked));
        }
        composition(CHAT_KIND, &config)
    }

    #[rstest]
    #[case::twitch("twitch", &[TWITCH_ICON, YOUTUBE_ICON], Some(TWITCH_ICON))]
    #[case::kick("Kick", &[TWITCH_ICON, KICK_ICON], Some(KICK_ICON))]
    #[case::youtube_fallback("youtube", &[TWITCH_ICON], Some(TWITCH_ICON))]
    #[case::no_platform("", &[YOUTUBE_ICON, KICK_ICON], Some(YOUTUBE_ICON))]
    #[case::none_chosen("twitch", &[], None)]
    fn platform_icon_prefers_sample_platform_then_first_chosen(
        #[case] platform: &str,
        #[case] chosen: &[&str],
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(with_icons(platform, chosen).platform_icon, expected);
    }

    #[rstest]
    #[case::sample_platform("twitch", &[TWITCH_ICON, YOUTUBE_ICON])]
    #[case::none_chosen("twitch", &[])]
    fn picture_key_matches_platform_icon(#[case] platform: &str, #[case] chosen: &[&str]) {
        let preview = with_icons(platform, chosen);

        assert_eq!(preview.picture_key(), preview.platform_icon);
    }
}

mod page {
    use super::*;

    #[test]
    fn default_row_width_is_full() {
        let page = chat_page_config(OverlayConfig::new(), OverlayMedia::default());

        assert_eq!(page[ROW_WIDTH], ROW_WIDTH_FULL);
    }

    #[test]
    fn maps_platform_to_icon_key() {
        let script = chat_assets().0;
        let mapped = common::js_block(script, "var PLATFORM_ICON_KEYS = {");

        for (platform, key) in PlatformId::ALL.into_iter().zip(PLATFORM_ICON_KEYS) {
            assert!(
                mapped.contains(&format!("{}: \"{key}\"", platform.as_str())),
                "{platform:?} {key}"
            );
        }
    }

    #[test]
    fn fit_rows_class_follows_row_width() {
        let (script, style) = chat_assets();

        assert!(
            script.contains(&format!("var ROW_WIDTH_FIT = \"{ROW_WIDTH_FIT}\";"))
                && script.contains(&format!("config.{ROW_WIDTH} === ROW_WIDTH_FIT"))
                && script.contains("var FIT_ROWS_CLASS = \"fit-rows\";")
                && style.contains("#rows.fit-rows .row {")
        );
    }
}
