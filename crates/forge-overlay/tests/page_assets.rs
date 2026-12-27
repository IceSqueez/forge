#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{ALERT_KIND, BLANK_KIND, registry};

use std::collections::BTreeSet;

use forge_overlay::config::POSITION_OPTIONS;
use forge_overlay::{
    BEHAVIOR_FILE, OverlayKindDescriptor, RESERVED_DIRECTORY, RUNTIME_ASSET, STYLE_FILE,
};
use rstest::rstest;

const ICON_BOX_MARKER: &str = "class=\"icon\"";

fn quoted_after(source: &str, marker: &str) -> Vec<String> {
    source
        .match_indices(marker)
        .filter_map(|(at, _)| {
            let rest = &source[at + marker.len()..];
            rest.find('"').map(|end| rest[..end].to_owned())
        })
        .collect()
}

fn without_line_comments(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
}

fn declared_keys(
    descriptor: &dyn OverlayKindDescriptor,
    delivered: Option<bool>,
) -> BTreeSet<&'static str> {
    descriptor
        .config_fields()
        .iter()
        .filter(|field| delivered.is_none_or(|wanted| field.delivered == wanted))
        .map(|field| field.field.key())
        .collect()
}

fn config_members(descriptor: &dyn OverlayKindDescriptor) -> Vec<String> {
    members_after(
        &without_line_comments(descriptor.page_assets().behavior),
        "config.",
    )
}

fn members_after(source: &str, marker: &str) -> Vec<String> {
    source
        .match_indices(marker)
        .map(|(at, _)| {
            source[at + marker.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect()
        })
        .filter(|member: &String| !member.is_empty())
        .collect()
}

#[rstest]
#[case::shared_runtime(format!("../{RESERVED_DIRECTORY}/{RUNTIME_ASSET}"))]
#[case::style_file(STYLE_FILE.to_owned())]
#[case::behavior_file(BEHAVIOR_FILE.to_owned())]
fn markup_references(#[case] needle: String) {
    for descriptor in registry().all() {
        assert!(
            descriptor.page_assets().markup.contains(&needle),
            "{}",
            descriptor.id()
        );
    }
}

#[test]
fn markup_binds_iff_visual_page() {
    for descriptor in registry().all() {
        let bindings = quoted_after(descriptor.page_assets().markup, "data-bind=\"");

        assert_eq!(
            !bindings.is_empty(),
            descriptor.has_visual_page(),
            "{}",
            descriptor.id()
        );
    }
}

#[test]
fn markup_binds_only_declared_keys() {
    for descriptor in registry().all() {
        let declared = declared_keys(descriptor, None);

        for bound in quoted_after(descriptor.page_assets().markup, "data-bind=\"") {
            assert!(
                declared.contains(bound.as_str()),
                "{} binds {bound}",
                descriptor.id()
            );
        }
    }
}

#[test]
fn behavior_reads_no_config_without_visual_page() {
    for descriptor in registry().all().filter(|d| !d.has_visual_page()) {
        assert_eq!(
            config_members(descriptor),
            Vec::<String>::new(),
            "{}",
            descriptor.id()
        );
    }
}

#[test]
fn behavior_reads_no_delivered_key() {
    for descriptor in registry().all() {
        let delivered = declared_keys(descriptor, Some(true));

        for member in config_members(descriptor) {
            assert!(
                !delivered.contains(member.as_str()),
                "{} reads config.{member}",
                descriptor.id()
            );
        }
    }
}

#[test]
fn behavior_reads_only_declared_keys() {
    for descriptor in registry().all() {
        let declared = declared_keys(descriptor, Some(false));

        for member in config_members(descriptor) {
            assert!(
                declared.contains(member.as_str()),
                "{} reads config.{member}",
                descriptor.id()
            );
        }
    }
}

#[rstest]
#[case::text_color("var(--text-color)")]
#[case::border_color("var(--border-color)")]
#[case::font("var(--font)")]
fn style_reads_custom_property(#[case] property: &str) {
    for descriptor in registry().all().filter(|d| d.has_visual_page()) {
        assert!(
            descriptor.page_assets().style.contains(property),
            "{}",
            descriptor.id()
        );
    }
}

#[test]
fn silent_look_declares_only_delivered_fields() {
    for descriptor in registry().all().filter(|d| !d.has_visual_page()) {
        for sectioned in descriptor.look_fields() {
            assert!(
                sectioned.delivered,
                "{} declares {}",
                descriptor.id(),
                sectioned.field.key()
            );
        }
    }
}

mod blank_look {
    use super::*;

    fn blank_assets() -> forge_overlay::PageAssets {
        registry()
            .get(BLANK_KIND)
            .expect("the blank look ships in this build")
            .page_assets()
    }

    #[test]
    fn registers_no_content_handler() {
        assert!(!blank_assets().behavior.contains("forge.content("));
    }

    #[test]
    fn markup_carries_no_inline_script() {
        assert!(!blank_assets().markup.contains("<script>"));
    }
}

#[test]
fn alert_icon_box_is_empty() {
    let markup = registry()
        .get(ALERT_KIND)
        .expect("the alert kind ships in this build")
        .page_assets()
        .markup;

    let at = markup
        .find(ICON_BOX_MARKER)
        .expect("the alert markup has an icon box");
    let rest = &markup[at..];
    let opened = rest.find('>').expect("the icon box tag is closed") + 1;
    let closed = rest.find("</div>").expect("the icon box element is closed");

    assert_eq!(rest[opened..closed].trim(), "");
}

#[rstest]
#[case::inner_html("innerHTML")]
#[case::outer_html("outerHTML")]
#[case::insert_adjacent_html("insertAdjacentHTML")]
#[case::document_write("document.write")]
#[case::eval("eval(")]
#[case::new_function("new Function")]
#[case::contextual_fragment("createContextualFragment")]
fn behavior_avoids_sink(#[case] sink: &str) {
    for descriptor in registry().all() {
        assert!(
            !without_line_comments(descriptor.page_assets().behavior).contains(sink),
            "{}",
            descriptor.id()
        );
    }
}

mod icon_tint {
    use super::*;

    fn alert_assets() -> forge_overlay::PageAssets {
        registry()
            .get(ALERT_KIND)
            .expect("the alert kind ships in this build")
            .page_assets()
    }

    fn behavior_constant(marker: &str) -> String {
        quoted_after(&without_line_comments(alert_assets().behavior), marker)
            .pop()
            .expect("the behavior names the constant")
    }

    #[test]
    fn style_reads_icon_source_property() {
        let property = behavior_constant("ICON_SOURCE_PROPERTY = \"");

        assert!(alert_assets().style.contains(&format!("var({property})")));
    }

    #[test]
    fn style_has_tinted_class_rule() {
        let class = behavior_constant("TINTED_CLASS = \"");

        assert!(alert_assets().style.contains(&format!(".icon.{class} {{")));
    }
}

#[test]
fn style_positions_only_offered_values() {
    for descriptor in registry().all() {
        for value in quoted_after(descriptor.page_assets().style, "body[data-position=\"") {
            assert!(
                POSITION_OPTIONS.contains(&value.as_str()),
                "{} styles {value}",
                descriptor.id()
            );
        }
    }
}

#[test]
fn style_has_no_retired_animation_rule() {
    for descriptor in registry().all() {
        assert!(
            !descriptor.page_assets().style.contains("data-animation"),
            "{}",
            descriptor.id()
        );
    }
}
