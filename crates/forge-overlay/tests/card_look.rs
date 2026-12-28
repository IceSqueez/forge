#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{
    ALERT_KIND, CARD_KIND, FRAME_KIND, GOAL_KIND, js_block, js_function, registry, text, with_kind,
};

use std::collections::BTreeMap;

use forge_overlay::config::{
    DURATION, FONT, HEADLINE, ICON, IMAGE, LABEL, SPEECH, SUBLINE, TARGET, TEXT_COLOR, VALUE,
};
use forge_overlay::motion::{EXIT, EXIT_MS};
use forge_overlay::{
    ConfigSection, OverlayConfig, OverlayKindDescriptor, effective_overlay_config,
};
use forge_registry::FormField;
use forge_types::NamesLanguage;

const SHOW_ENDING_KEYS: [&str; 3] = [DURATION, EXIT, EXIT_MS];

fn layout(descriptor: &dyn OverlayKindDescriptor) -> Vec<(ConfigSection, bool, &'static str)> {
    descriptor
        .config_fields()
        .iter()
        .flat_map(|sectioned| {
            let keys = match &sectioned.field {
                FormField::Optional { key, inner, .. } => vec![*key, inner.key()],
                field => vec![field.key()],
            };
            keys.into_iter()
                .map(|key| (sectioned.section, sectioned.delivered, key))
        })
        .collect()
}

fn one(key: &str, value: &str) -> OverlayConfig {
    OverlayConfig::from([(key.to_owned(), text(value))])
}

fn opening(stored: &OverlayConfig) -> OverlayConfig {
    opening_of(CARD_KIND, stored)
}

fn opening_of(kind_id: &str, stored: &OverlayConfig) -> OverlayConfig {
    with_kind(kind_id, |descriptor| descriptor.opening_content(stored))
        .expect("a retaining kind opens on the content its panel holds")
}

fn replaces(before: &OverlayConfig, after: &OverlayConfig) -> bool {
    with_kind(CARD_KIND, |card| card.panel_replaces_content(before, after))
}

fn behavior(kind_id: &str) -> &'static str {
    with_kind(kind_id, |descriptor| descriptor.page_assets().behavior)
}

fn card_script() -> &'static str {
    let composed = behavior(CARD_KIND);
    let own = composed
        .find("forge.ready(")
        .expect("the card script waits for its config");
    &composed[own..]
}

fn texts(pairs: &[(&str, &str)]) -> OverlayConfig {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), text(value)))
        .collect()
}

#[test]
fn form_matches_alert_without_show_ending_fields() {
    let alert: Vec<_> = with_kind(ALERT_KIND, layout)
        .into_iter()
        .filter(|(_, _, key)| !SHOW_ENDING_KEYS.contains(key))
        .collect();

    assert_eq!(with_kind(CARD_KIND, layout), alert);
}

mod opening_content {
    use super::*;

    #[test]
    fn returns_saved_panel_content() {
        let cases: [(&str, &[(&str, &str)]); 3] = [
            (
                CARD_KIND,
                &[(HEADLINE, "Be right back"), (SUBLINE, "Grabbing tea")],
            ),
            (FRAME_KIND, &[(HEADLINE, "Nova"), (SUBLINE, "On air")]),
            (
                GOAL_KIND,
                &[(LABEL, "Bits goal"), (VALUE, "7"), (TARGET, "50")],
            ),
        ];
        for (kind_id, saved) in cases {
            let content = opening_of(kind_id, &texts(saved));

            for (key, value) in saved {
                assert_eq!(content.get(*key), Some(&text(value)), "{key}");
            }
        }
    }

    #[test]
    fn card_uses_default_words_when_nothing_saved() {
        let content = opening(&OverlayConfig::new());

        assert_eq!(
            (content.get(HEADLINE), content.get(SUBLINE)),
            (
                Some(&text("Welcome to the stream")),
                Some(&text("Say hi in chat"))
            )
        );
    }

    #[test]
    fn card_omits_saved_speech() {
        let content = opening(&one(SPEECH, "Welcome everyone"));

        assert!(!content.contains_key(SPEECH));
    }

    #[test]
    fn present_only_for_retaining_kinds() {
        for descriptor in registry().all() {
            let opens = descriptor
                .opening_content(&descriptor.default_config())
                .is_some();

            assert_eq!(
                opens,
                [CARD_KIND, FRAME_KIND, GOAL_KIND].contains(&descriptor.id()),
                "{}",
                descriptor.id()
            );
        }
    }
}

mod panel_edit {
    use super::*;

    #[test]
    fn replaces_only_kind_content_keys() {
        let image = "sha256-0000000000000000000000000000000000000000000000000000000000000000";
        let probes = [
            (HEADLINE, "Edited"),
            (SUBLINE, "Edited"),
            (ICON, "star"),
            (IMAGE, image),
            (LABEL, "Edited"),
            (VALUE, "Edited"),
            (TARGET, "Edited"),
            (TEXT_COLOR, "#ff8800"),
            (FONT, "Inter"),
        ];
        let expected: BTreeMap<&str, Vec<&str>> = BTreeMap::from([
            (CARD_KIND, vec![HEADLINE, SUBLINE, ICON, IMAGE]),
            (FRAME_KIND, vec![HEADLINE, SUBLINE]),
            (GOAL_KIND, vec![LABEL, VALUE, TARGET]),
        ]);

        for descriptor in registry().all() {
            let base = descriptor.default_config();
            let replacing: Vec<&str> = probes
                .iter()
                .filter(|(key, value)| descriptor.panel_replaces_content(&base, &one(key, value)))
                .map(|(key, _)| *key)
                .collect();
            assert_eq!(
                replacing,
                expected.get(descriptor.id()).cloned().unwrap_or_default(),
                "{}",
                descriptor.id()
            );
        }
    }

    #[test]
    fn unchanged_words_keep_content() {
        let saved = one(HEADLINE, "Starting soon");

        assert!(!replaces(&saved, &saved.clone()));
    }

    #[test]
    fn default_valued_word_keeps_content() {
        assert!(!replaces(
            &OverlayConfig::new(),
            &one(HEADLINE, "Welcome to the stream")
        ));
    }
}

#[test]
fn preview_matches_alert_image_surface_and_card() {
    let stored = one(IMAGE, "sha256-picture");
    let drawn = |kind_id| {
        with_kind(kind_id, |descriptor| {
            let shown = descriptor.preview(
                &effective_overlay_config(descriptor, &stored),
                NamesLanguage::En,
            );
            (shown.image, shown.surface, shown.card)
        })
    };

    let card = drawn(CARD_KIND);

    assert!(
        card.0.is_some() && card.1.is_some() && card.2.is_some(),
        "the card preview leaves out a part its page draws: {card:?}"
    );
    assert_eq!(card, drawn(ALERT_KIND));
}

mod page {
    use super::*;

    #[test]
    fn starts_hidden() {
        let markup = with_kind(CARD_KIND, |card| card.page_assets().markup);

        assert!(markup.contains(r#"<div id="stage" class="hidden">"#));
    }

    #[test]
    fn does_not_reveal_on_ready() {
        let script = card_script();
        let ready = js_block(script, "forge.ready(function (config) {");
        let delivery = js_block(script, "forge.content(function (values) {");
        let before_delivery = ready.replace(delivery, "");

        assert!(!before_delivery.contains("present(") && !before_delivery.contains("forge.show("));
    }

    #[test]
    fn presents_on_delivery() {
        let delivery = js_block(card_script(), "forge.content(function (values) {");

        assert!(delivery.contains("present("));
    }

    #[test]
    fn shows_without_timer() {
        let present = js_function(card_script(), "present");

        assert!(present.contains("forge.show(STAGE_SELECTOR);"));
    }

    #[test]
    fn hides_on_empty_delivery() {
        let present = js_function(card_script(), "present");

        assert!(present.contains(r#"querySelector(STAGE_SELECTOR).classList.add("hidden")"#));
    }

    #[test]
    fn hides_empty_parts() {
        let present = js_function(card_script(), "present");

        assert!(
            present.contains("var worded = Boolean(headline) || Boolean(subline);")
                && present.contains("querySelector(BODY_SELECTOR).hidden = !worded;")
                && present.contains("querySelector(MESSAGE_SELECTOR).hidden = !worded && !iconed;")
        );
    }
}

#[test]
fn style_removes_hidden_part_from_layout() {
    let style = with_kind(CARD_KIND, |card| card.page_assets().style);

    assert!(style.contains("\n[hidden] {\n  display: none !important;\n}"));
}

mod behavior {
    use super::*;

    #[test]
    fn declares_called_helper() {
        for kind_id in [ALERT_KIND, CARD_KIND] {
            for helper in [
                "placeIcon",
                "paintSurface",
                "sizeCard",
                "placeImage",
                "playImage",
            ] {
                assert!(behavior(kind_id).contains(&format!("function {helper}(")));
            }
        }
    }

    #[test]
    fn declares_read_constant() {
        for kind_id in [ALERT_KIND, CARD_KIND] {
            for constant in ["STAGE_SELECTOR", "SHOW_IMAGE_KEY"] {
                assert!(behavior(kind_id).contains(&format!("var {constant} =")));
            }
        }
    }

    #[test]
    fn alert_shows_for_timed_window() {
        assert!(behavior(ALERT_KIND).contains(
            "forge.show(STAGE_SELECTOR, durationMs || config.duration * 1000 || FALLBACK_MS);"
        ));
    }
}
