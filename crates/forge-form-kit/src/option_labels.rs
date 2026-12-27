use forge_components::{TrArgs, ftl_id, tr_find, tr_lookup};

use forge_ui_base::scoped_copy;

const OPTION_PREFIX: &str = "opt_";
const DURATION_SECONDS_KEY: &str = "duration_seconds";
const SECONDS_LABEL_KEY: &str = "opt_duration_seconds_value";

pub fn option_label(kind_id: &str, key: &str, option: &str) -> String {
    seconds_label(key, option)
        .or_else(|| scoped_copy(OPTION_PREFIX, kind_id, &field_option(key, option)))
        .unwrap_or_else(|| option.to_owned())
}

pub fn shared_option_label(key: &str, option: &str) -> String {
    let id = format!("{OPTION_PREFIX}{}", field_option(key, option));
    tr_find(&ftl_id(&id), None).unwrap_or_else(|| option.to_owned())
}

fn field_option(key: &str, option: &str) -> String {
    format!("{key}__{option}")
}

fn seconds_label(key: &str, option: &str) -> Option<String> {
    (key == DURATION_SECONDS_KEY && option.parse::<u32>().is_ok()).then(|| {
        let args = TrArgs::new().set("seconds", option.to_owned());
        tr_lookup(SECONDS_LABEL_KEY, Some(&args))
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use forge_components::tr_find;
    use forge_overlay::config::SLOT;
    use forge_overlay::kinds::register_builtin_kinds;
    use forge_overlay::motion::{
        ENTRANCE, ENTRANCE_OPTIONS, EXIT, EXIT_OPTIONS, INTENSITY, INTENSITY_OPTIONS, TEXT_EFFECT,
        TEXT_EFFECT_OPTIONS, TEXT_UNIT, TEXT_UNIT_OPTIONS,
    };
    use forge_overlay::{OverlayKindRegistry, SLOT_OPTIONS};
    use forge_platform_core::SENDER_FIELD;
    use forge_registry::FormField;
    use forge_storage::Language;
    use forge_types::{LATEST_DONATION_SLOT, NOW_PLAYING_SLOT};
    use rstest::rstest;

    use super::*;
    use crate::test_support::every_registry_entry;
    use crate::test_support::install_language;

    const DASHES: [char; 4] = ['\u{2014}', '\u{2013}', '\u{2012}', '\u{2015}'];
    const SELECT_KEYS_WITH_UNTRANSLATED_OPTIONS: &[&str] = &[
        "content_type",
        "font",
        "main_text_color",
        "text_color",
        "border_color",
        "background_color",
    ];

    type Scoped = (String, &'static str, &'static str);
    type Shared = (&'static str, &'static str);

    #[derive(Default)]
    struct DeclaredOptions {
        scoped: BTreeSet<Scoped>,
        shared: BTreeSet<Shared>,
    }

    impl DeclaredOptions {
        fn collect(&mut self, field: &FormField, owner: &str) {
            match field {
                FormField::Select { key, options, .. } | FormField::Swatch { key, options, .. } => {
                    for option in *options {
                        self.scoped.insert((owner.to_owned(), *key, *option));
                    }
                }
                FormField::UnitAmount {
                    unit_key, bounds, ..
                } => {
                    for unit in bounds.units {
                        self.shared.insert((*unit_key, unit.value));
                    }
                }
                FormField::Optional { inner, .. } => self.collect(inner, owner),
                _ => {}
            }
        }

        fn add_shared(&mut self, key: &'static str, options: &'static [&'static str]) {
            self.shared
                .extend(options.iter().map(|option| (key, *option)));
        }
    }

    async fn declared_options() -> DeclaredOptions {
        let (triggers, sub_actions) = every_registry_entry().await;
        let mut declared = DeclaredOptions::default();
        for descriptor in triggers.all() {
            for field in descriptor.config_fields() {
                declared.collect(&field, descriptor.id());
            }
        }
        for runner in sub_actions.all() {
            for field in runner.config_fields() {
                declared.collect(&field, runner.id());
            }
        }
        let mut overlays = OverlayKindRegistry::new();
        register_builtin_kinds(&mut overlays).unwrap();
        for kind in overlays.all() {
            for sectioned in kind.config_fields() {
                declared.collect(&sectioned.field, kind.id());
            }
        }
        declared.add_shared(ENTRANCE, ENTRANCE_OPTIONS);
        declared.add_shared(EXIT, EXIT_OPTIONS);
        declared.add_shared(TEXT_EFFECT, TEXT_EFFECT_OPTIONS);
        declared.add_shared(TEXT_UNIT, TEXT_UNIT_OPTIONS);
        declared.add_shared(INTENSITY, INTENSITY_OPTIONS);
        declared.add_shared(SLOT, SLOT_OPTIONS);
        declared
            .scoped
            .retain(|(_, key, _)| !SELECT_KEYS_WITH_UNTRANSLATED_OPTIONS.contains(key));
        declared
    }

    fn has_scoped_key(kind: &str, key: &str, option: &str) -> bool {
        seconds_label(key, option).is_some()
            || scoped_copy(OPTION_PREFIX, kind, &field_option(key, option)).is_some()
    }

    fn has_shared_key(key: &str, option: &str) -> bool {
        let id = format!("{OPTION_PREFIX}{}", field_option(key, option));
        tr_find(&ftl_id(&id), None).is_some()
    }

    mod catalog {
        use super::*;

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        #[tokio::test]
        async fn every_declared_option_has_catalog_key(#[case] language: Language) {
            let declared = declared_options().await;
            assert!(declared.shared.contains(&("delay_unit", "minutes")));
            assert!(
                declared
                    .scoped
                    .iter()
                    .any(|(_, key, option)| *key == SENDER_FIELD && *option == "streamer")
            );
            install_language(language);

            let scoped: Vec<String> = declared
                .scoped
                .iter()
                .filter(|(kind, key, option)| !has_scoped_key(kind, key, option))
                .map(|(kind, key, option)| format!("{kind} {key}={option}"))
                .collect();
            let shared: Vec<String> = declared
                .shared
                .iter()
                .filter(|(key, option)| !has_shared_key(key, option))
                .map(|(key, option)| format!("{key}={option}"))
                .collect();
            assert_eq!(
                (scoped, shared),
                (Vec::new(), Vec::new()),
                "labels fall back to the raw wire value"
            );
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        #[tokio::test]
        async fn options_of_one_field_have_distinct_labels(#[case] language: Language) {
            let declared = declared_options().await;
            install_language(language);
            let mut fields: BTreeMap<(String, &str), Vec<String>> = BTreeMap::new();
            for (kind, key, option) in &declared.scoped {
                fields
                    .entry((kind.clone(), *key))
                    .or_default()
                    .push(option_label(kind, key, option));
            }
            for (key, option) in &declared.shared {
                fields
                    .entry((String::new(), *key))
                    .or_default()
                    .push(shared_option_label(key, option));
            }

            for (field, labels) in fields {
                let distinct: BTreeSet<&String> = labels.iter().collect();
                assert_eq!(distinct.len(), labels.len(), "{field:?}: {labels:?}");
            }
        }

        #[tokio::test]
        async fn ukrainian_labels_use_plain_hyphens_only() {
            let declared = declared_options().await;
            install_language(Language::Uk);
            let labels = declared
                .scoped
                .iter()
                .map(|(kind, key, option)| option_label(kind, key, option))
                .chain(
                    declared
                        .shared
                        .iter()
                        .map(|(key, option)| shared_option_label(key, option)),
                );

            for label in labels {
                assert!(!label.contains(DASHES), "{label}");
            }
        }
    }

    mod option_label {
        use super::*;

        #[rstest]
        #[case::unknown_value("core.string.trim", "mode", "teleport")]
        #[case::wrong_case_value("core.string.trim", "mode", "BOTH")]
        #[case::empty_value("core.string.trim", "urgency", "")]
        #[case::unknown_color("twitch.chat.send_announcement", "color", "red")]
        #[case::wrong_case_color("twitch.chat.send_announcement", "color", "Blue")]
        #[case::unknown_sender("twitch.chat.send_message", SENDER_FIELD, "moderator")]
        #[case::wrong_case_sender("twitch.chat.send_message", SENDER_FIELD, "Bot")]
        #[case::unknown_field("twitch.chat.send_message", "no_such_field", "on")]
        #[case::non_numeric_seconds("no.such.kind", "duration_seconds", "soon")]
        #[case::negative_seconds("no.such.kind", "duration_seconds", "-5")]
        #[case::seconds_past_u32_max("no.such.kind", "duration_seconds", "4294967296")]
        fn falls_back_to_raw_value(#[case] kind: &str, #[case] key: &str, #[case] option: &str) {
            install_language(Language::En);

            assert_eq!(option_label(kind, key, option), option);
        }

        #[rstest]
        #[case::announcement_color("twitch.chat.send_announcement", "color", "blue", "Blue")]
        #[case::time_format("core.time.now", "format", "iso8601", "ISO 8601")]
        #[case::time_unit("core.time.add", "unit", "hours", "Hours")]
        #[case::midi_direction("midi.send", "direction", "input", "Input")]
        #[case::file_mode("core.file.write", "mode", "append", "Append")]
        #[case::global_urgency("any.kind", "urgency", "low", "Low")]
        fn resolves_scoped_label_for_owner(
            #[case] kind: &str,
            #[case] key: &str,
            #[case] option: &str,
            #[case] expected: &str,
        ) {
            install_language(Language::En);

            assert_eq!(option_label(kind, key, option), expected);
        }

        #[rstest]
        #[case::reply_color("twitch.chat.reply", "color", "blue")]
        #[case::file_format("core.file.write", "format", "iso8601")]
        #[case::poll_unit("twitch.poll.create", "unit", "hours")]
        #[case::obs_direction("obs.send", "direction", "input")]
        #[case::trim_mode("core.string.trim", "mode", "append")]
        fn keeps_scoped_label_from_other_kind(
            #[case] kind: &str,
            #[case] key: &str,
            #[case] option: &str,
        ) {
            install_language(Language::En);

            assert_eq!(option_label(kind, key, option), option);
        }

        #[test]
        fn reaches_key_of_wire_value_with_spaces() {
            install_language(Language::Uk);

            assert_eq!(
                option_label("core.file.read", "read_as", "Lines array"),
                "Масив рядків"
            );
        }

        #[rstest]
        #[case::en_zero(Language::En, "0", "s")]
        #[case::en_small(Language::En, "7", "s")]
        #[case::en_u32_max(Language::En, "4294967295", "s")]
        #[case::uk_zero(Language::Uk, "0", "с")]
        #[case::uk_small(Language::Uk, "7", "с")]
        #[case::uk_u32_max(Language::Uk, "4294967295", "с")]
        fn reads_duration_seconds_up_to_u32_max(
            #[case] language: Language,
            #[case] option: &str,
            #[case] unit: &str,
        ) {
            install_language(language);

            let label = option_label("any.kind", DURATION_SECONDS_KEY, option)
                .replace(crate::test_support::FORMAT_ISOLATES, "");

            assert_eq!(label, format!("{option} {unit}"));
        }
    }

    mod shared_option_label {
        use super::*;

        #[rstest]
        #[case::slot_from_newer_build(SLOT, "written_by_a_newer_build")]
        #[case::slot_value_under_other_field("platform", LATEST_DONATION_SLOT)]
        #[case::unknown_entrance(ENTRANCE, "teleport")]
        #[case::unknown_field("no_such_field", "on")]
        fn falls_back_to_raw_value(#[case] key: &str, #[case] option: &str) {
            install_language(Language::En);

            assert_eq!(shared_option_label(key, option), option);
        }

        #[test]
        fn reaches_key_of_hyphenated_wire_value() {
            install_language(Language::Uk);

            assert_eq!(shared_option_label(ENTRANCE, "slide-up"), "Виїзд знизу");
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn latest_slots_read_as_distinct_translated_labels(#[case] language: Language) {
            install_language(language);

            let donation = shared_option_label(SLOT, LATEST_DONATION_SLOT);
            let playing = shared_option_label(SLOT, NOW_PLAYING_SLOT);

            assert!(
                donation != playing
                    && donation != LATEST_DONATION_SLOT
                    && playing != NOW_PLAYING_SLOT,
                "{donation} / {playing}"
            );
        }
    }
}
