use crate::common::{CHAT_KIND, text, with_kind};

use std::collections::BTreeSet;

use forge_overlay::config::EVENT;
use forge_overlay::{OVERLAY_MESSAGES, OverlayConfig, delivered_content};
use forge_registry::{CHAT_EVENT_VARIABLE, ChatEventKind};
use forge_types::{ArgStack, NamesLanguage, Variant};
use rstest::rstest;

fn delivered_event(supplied: &OverlayConfig, args: &ArgStack) -> Variant {
    with_kind(CHAT_KIND, |descriptor| {
        delivered_content(descriptor, supplied, args)
    })
    .remove(EVENT)
    .unwrap_or_else(|| text("missing"))
}

fn implied_label(kind: ChatEventKind, language: NamesLanguage) -> String {
    let args = kind.marked(ArgStack::new().with_names_language(language));
    match delivered_event(&OverlayConfig::new(), &args) {
        Variant::String(label) => label,
        _ => String::new(),
    }
}

fn one(key: &str, value: &str) -> OverlayConfig {
    OverlayConfig::from([(key.to_owned(), text(value))])
}

#[rstest]
#[case::en(NamesLanguage::En, OVERLAY_MESSAGES.en_ftl)]
#[case::uk(NamesLanguage::Uk, OVERLAY_MESSAGES.uk_ftl)]
fn label_comes_from_language_catalog(#[case] language: NamesLanguage, #[case] ftl: &str) {
    for kind in ChatEventKind::ALL {
        let label = implied_label(kind, language);

        assert!(
            !label.trim().is_empty()
                && ftl
                    .lines()
                    .any(|line| line.ends_with(&format!("= {label}"))),
            "{kind:?}: {label:?} is not a catalog value"
        );
    }
}

#[rstest]
#[case::en(NamesLanguage::En)]
#[case::uk(NamesLanguage::Uk)]
fn label_is_distinct_per_kind(#[case] language: NamesLanguage) {
    let labels: BTreeSet<String> = ChatEventKind::ALL
        .into_iter()
        .map(|kind| implied_label(kind, language))
        .collect();

    assert_eq!(labels.len(), ChatEventKind::ALL.len());
}

#[test]
fn label_follows_run_language() {
    let in_language = |language| {
        ChatEventKind::ALL
            .into_iter()
            .map(|kind| implied_label(kind, language))
            .collect::<Vec<_>>()
    };

    assert_ne!(
        in_language(NamesLanguage::En),
        in_language(NamesLanguage::Uk)
    );
}

#[rstest]
#[case::absent(ArgStack::new())]
#[case::unknown(ArgStack::new().set(CHAT_EVENT_VARIABLE.to_owned(), text("host")))]
fn label_empty_without_known_event(#[case] args: ArgStack) {
    assert_eq!(delivered_event(&OverlayConfig::new(), &args), text(""));
}

#[test]
fn explicit_event_overrides_implied() {
    let args = ChatEventKind::Raid.marked(ArgStack::new());

    assert_eq!(
        delivered_event(&one(EVENT, "Big raid"), &args),
        text("Big raid")
    );
}
