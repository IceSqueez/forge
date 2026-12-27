#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test fixtures assert directly"
)]
use crate::common::{LATEST_KIND, registry, text};

use std::collections::BTreeMap;

use forge_overlay::config::{PLATFORM, SLOT};
use forge_overlay::{
    LatestBinding, OverlayConfig, OverlayKindDescriptor, SampleContext, latest_binding,
    latest_content, sample_content,
};
use forge_types::{LatestScope, LatestValue, NOW_PLAYING_SLOT, latest_fields};
use rstest::rstest;
use time::OffsetDateTime;

fn config(pairs: &[(&str, &str)]) -> OverlayConfig {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), text(value)))
        .collect()
}

fn donation(fields: &[(&str, &str)]) -> LatestValue {
    LatestValue::new(
        "donatello",
        OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap(),
        fields
            .iter()
            .map(|(key, value)| ((*key).to_owned(), text(value)))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn with_latest<R>(body: impl FnOnce(&dyn OverlayKindDescriptor) -> R) -> R {
    let reg = registry();
    body(reg.get(LATEST_KIND).expect("the latest look is registered"))
}

fn content_of(stored: &OverlayConfig, value: Option<&LatestValue>) -> OverlayConfig {
    with_latest(|look| latest_content(look, stored, value, forge_types::NamesLanguage::En))
}

fn private_note() -> LatestValue {
    donation(&[
        (latest_fields::USER_NAME, "Olena"),
        ("message", "a private note"),
    ])
}

mod content {
    use super::*;

    #[test]
    fn expands_lines_from_record() {
        let stored = config(&[
            ("label", "Top of %platform%"),
            ("headline", "%user_name%!"),
            ("subline", "%amount_formatted% via %platform%"),
            ("placeholder", "nothing yet"),
        ]);
        let value = donation(&[
            (latest_fields::USER_NAME, "Olena"),
            (latest_fields::AMOUNT_FORMATTED, "150 UAH"),
        ]);

        assert_eq!(
            content_of(&stored, Some(&value)),
            config(&[
                ("label", "Top of donatello"),
                ("headline", "Olena!"),
                ("subline", "150 UAH via donatello"),
            ])
        );
    }

    #[test]
    fn empty_slot_renders_label_and_placeholder_only() {
        let stored = config(&[
            ("label", "Last tip"),
            ("headline", "%user_name%"),
            ("placeholder", "Be the first"),
        ]);

        assert_eq!(
            content_of(&stored, None),
            config(&[("label", "Last tip"), ("placeholder", "Be the first")])
        );
    }

    #[test]
    fn keeps_unknown_token_verbatim() {
        let stored = config(&[("headline", "%user_name% %no_such_field%")]);
        let value = donation(&[(latest_fields::USER_NAME, "Olena")]);

        assert_eq!(
            content_of(&stored, Some(&value)).get("headline"),
            Some(&text("Olena %no_such_field%"))
        );
    }

    #[rstest]
    #[case::filled_slot(Some(private_note()))]
    #[case::empty_slot(None)]
    fn omits_donor_message(#[case] value: Option<LatestValue>) {
        let content = content_of(&config(&[("message", "%message%")]), value.as_ref());

        assert!(!content.contains_key("message"), "{content:?}");
    }

    #[test]
    fn keeps_donor_message_out_of_other_fields() {
        let stored = config(&[("message", "%message%")]);

        let content = content_of(&stored, Some(&private_note()));

        assert!(
            content
                .values()
                .all(|held| !held.as_str().unwrap_or_default().contains("a private note")),
            "{content:?}"
        );
    }
}

mod latest_binding {
    use super::*;

    fn stored_binding() -> LatestBinding {
        let stored = config(&[(SLOT, NOW_PLAYING_SLOT), (PLATFORM, "spotify")]);
        with_latest(|look| latest_binding(look, &stored)).expect("a slot binding")
    }

    #[test]
    fn none_for_non_latest_look() {
        let reg = registry();

        for descriptor in reg.all().filter(|look| look.id() != LATEST_KIND) {
            assert_eq!(
                latest_binding(descriptor, &OverlayConfig::new()),
                None,
                "{}",
                descriptor.id()
            );
        }
    }

    #[test]
    fn uses_stored_slot_and_platform() {
        assert_eq!(
            stored_binding(),
            LatestBinding {
                slot: NOW_PLAYING_SLOT.to_owned(),
                platform: "spotify".to_owned(),
            }
        );
    }

    #[test]
    fn scope_is_stored_platform() {
        assert_eq!(stored_binding().scope(), LatestScope::Platform("spotify"));
    }
}

#[test]
fn sample_for_now_playing_slot_draws_track() {
    let stored = config(&[
        ("slot", NOW_PLAYING_SLOT),
        ("headline", "%title%"),
        ("subline", "%artist%"),
    ]);

    let content = with_latest(|look| sample_content(look, &stored, &SampleContext::neutral()));

    assert_eq!(
        (content.get("headline"), content.get("subline")),
        (Some(&text("Midnight Drive")), Some(&text("Nova Lines")))
    );
}
