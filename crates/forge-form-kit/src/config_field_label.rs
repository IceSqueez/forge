use forge_components::tr;
use forge_platform_core::{SENDER_FIELD, SenderPreference};
use forge_registry::CHAT_SEND_KIND_ID;
use forge_registry::FormField;
use gpui::SharedString;

use crate::config_form::ConfigField;
use forge_ui_base::{LABEL_PREFIX, OPTIONAL_PREFIX, scoped_copy, short_label};

const PLACEHOLDER_PREFIX: &str = "field_placeholder_";
const PLATFORM_NEUTRAL_SENDER_STEPS: [&str; 1] = [CHAT_SEND_KIND_ID];

pub fn config_field_labels(kind_id: &str, spec: &FormField, out: &mut Vec<SharedString>) {
    out.push(field_label(kind_id, spec).into());
    if let FormField::Optional { inner, .. } = spec {
        config_field_labels(kind_id, inner, out);
    }
}

pub fn row_label(labels: &[SharedString], index: usize, field: &ConfigField) -> SharedString {
    labels
        .get(index)
        .cloned()
        .unwrap_or_else(|| SharedString::from(field.key().to_owned()))
}

pub fn form_field_label(kind_id: &str, fields: &[FormField], key: &str) -> Option<String> {
    fields
        .iter()
        .find_map(|spec| declaring_spec(spec, key))
        .map(|spec| short_label(&field_label(kind_id, spec)))
        .filter(|label| !label.is_empty())
}

pub fn field_label(kind_id: &str, spec: &FormField) -> String {
    scoped_copy(copy_prefix(spec), kind_id, spec.key()).unwrap_or_else(|| spec.label().to_owned())
}

fn copy_prefix(spec: &FormField) -> &'static str {
    match spec {
        FormField::Optional { .. } => OPTIONAL_PREFIX,
        _ => LABEL_PREFIX,
    }
}

pub fn field_placeholder(kind_id: &str, key: &str, english: &str) -> String {
    if english.is_empty() {
        return String::new();
    }
    scoped_copy(PLACEHOLDER_PREFIX, kind_id, key).unwrap_or_else(|| english.to_owned())
}

pub fn sender_field_helper(kind_id: &str, key: &str) -> Option<String> {
    (key == SENDER_FIELD && PLATFORM_NEUTRAL_SENDER_STEPS.contains(&kind_id))
        .then(|| tr!("sender_field_twitch_only_helper"))
}

pub fn sender_bot_warning(kind_id: &str, key: &str, selected: &str) -> Option<String> {
    (key == SENDER_FIELD
        && PLATFORM_NEUTRAL_SENDER_STEPS.contains(&kind_id)
        && selected == SenderPreference::BotOnly.as_str())
    .then(|| tr!("sender_bot_posts_as_streamer_warning"))
}

fn declaring_spec<'a>(spec: &'a FormField, key: &str) -> Option<&'a FormField> {
    match spec {
        FormField::Optional { inner, .. } => {
            declaring_spec(inner, key).or_else(|| (spec.key() == key).then_some(spec))
        }
        FormField::UnitAmount { unit_key, .. } if *unit_key == key => Some(spec),
        _ => (spec.key() == key).then_some(spec),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_components::{CatalogLanguage, install_thread_language};
    use forge_storage::Language;
    use rstest::rstest;
    use std::collections::BTreeSet;

    use crate::test_support::every_registry_entry;
    use crate::test_support::install_language;

    const EN_FTL: &str = include_str!("../locales/en/form_kit.ftl");
    const UK_FTL: &str = include_str!("../locales/uk/form_kit.ftl");
    const FIELD_KEY_PREFIX: &str = "field_";
    const INTENTIONAL_EN_REWORDINGS: &[(&str, &str, &str)] = &[
        (
            "core",
            "Base Datetime (or %var%)",
            "Base date-time (or %var%)",
        ),
        ("core", "Create Parent Directories", "Create parent folders"),
        (
            "core",
            "Directory Path (relative to the files folder)",
            "Folder path (relative to the files folder)",
        ),
        (
            "core",
            "End Index (-1 = to end, exclusive)",
            "End index (-1 = to the end, exclusive)",
        ),
        (
            "core",
            "From (datetime or %var%)",
            "From (date-time or %var%)",
        ),
        ("core", "Include Directories", "Include folders"),
        ("core", "Keep running action", "Keep the running action"),
        (
            "core",
            "Max Length (0 = unbounded)",
            "Max length (0 = unlimited)",
        ),
        ("core", "Search", "Search for"),
        (
            "core",
            "Source (datetime or %var%)",
            "Source (date-time or %var%)",
        ),
        ("core", "Source String", "Source text"),
        (
            "core",
            "Start Index (0-based, chars)",
            "Start index (0-based, characters)",
        ),
        ("core", "To (datetime or %var%)", "To (date-time or %var%)"),
        (
            "donation",
            "Donation service (leave empty to match any)",
            "Filter by donation service",
        ),
        ("midi", "Channel (leave empty for any)", "Filter by channel"),
        (
            "midi",
            "Controller (leave empty for any)",
            "Filter by controller",
        ),
        ("midi", "Device (leave empty for any)", "Filter by device"),
        (
            "midi",
            "Direction (leave empty for any)",
            "Filter by direction",
        ),
        ("midi", "Note (leave empty for any)", "Filter by note"),
        ("midi", "Program (leave empty for any)", "Filter by program"),
        (
            "obs",
            "Scene name (leave empty to match any)",
            "Filter by scene",
        ),
        (
            "obs",
            "Source name (leave empty to match any)",
            "Filter by source",
        ),
        (
            "timer",
            "Minimum chat messages since last fire",
            "Min chat messages",
        ),
        (
            "twitch",
            "Maximum bits (0 = no maximum)",
            "Max bits (0 = no limit)",
        ),
        ("twitch", "Minimum bits", "Min bits"),
        ("twitch", "Minimum donation (cents)", "Min donation (cents)"),
        ("twitch", "Minimum level", "Min level"),
        ("twitch", "Reward ID", "Reward"),
        (
            "twitch",
            "Reward ID (leave blank to match any reward)",
            "Reward (empty = any)",
        ),
        (
            "twitch",
            "Reward title (used only when Reward ID is blank; leave blank to match any)",
            "Reward title (if no reward chosen)",
        ),
    ];

    const PRECEDENCE_FTL: &str = "\
field_label_demo_step_alpha__k1 = Kind
field_label_demo__k1 = Namespace
field_label_k1 = Global
field_label_demo__k2 = Namespace
field_label_k2 = Global
field_label_k3 = Global
";

    fn install_ftl(source: &str) {
        install_thread_language(CatalogLanguage::En, &[source]);
    }

    fn text(key: &'static str, label: &'static str) -> FormField {
        FormField::Text {
            key,
            label,
            placeholder: "",
        }
    }

    fn midi_channel_filter() -> FormField {
        FormField::Optional {
            key: "channel",
            label: "Channel (leave empty for any)",
            inner: Box::new(FormField::Integer {
                key: "channel",
                label: "Channel",
                min: 0,
                max: 15,
            }),
        }
    }

    fn flatten(spec: FormField, out: &mut Vec<FormField>) {
        if let FormField::Optional { inner, .. } = &spec {
            flatten((**inner).clone(), out);
        }
        out.push(spec);
    }

    struct RegistryField {
        kind_id: String,
        is_trigger: bool,
        spec: FormField,
    }

    impl RegistryField {
        fn namespace(&self) -> &str {
            self.kind_id.split('.').next().unwrap_or_default()
        }

        fn has_bundle_copy(&self) -> bool {
            scoped_copy(copy_prefix(&self.spec), &self.kind_id, self.spec.key()).is_some()
        }

        fn describe(&self) -> String {
            format!("{} {}", self.kind_id, self.spec.key())
        }
    }

    async fn every_registry_field() -> Vec<RegistryField> {
        let (triggers, sub_actions) = every_registry_entry().await;
        let mut owners: Vec<(String, bool, Vec<FormField>)> = triggers
            .all()
            .map(|descriptor| (descriptor.id().to_owned(), true, descriptor.config_fields()))
            .collect();
        owners.extend(
            sub_actions
                .all()
                .map(|runner| (runner.id().to_owned(), false, runner.config_fields())),
        );
        let mut fields = Vec::new();
        for (kind_id, is_trigger, specs) in owners {
            for spec in specs {
                let mut flat = Vec::new();
                flatten(spec, &mut flat);
                fields.extend(flat.into_iter().map(|spec| RegistryField {
                    kind_id: kind_id.clone(),
                    is_trigger,
                    spec,
                }));
            }
        }
        fields
    }

    fn field_entries(source: &str) -> Vec<(&str, &str)> {
        source
            .lines()
            .filter(|line| line.starts_with(FIELD_KEY_PREFIX))
            .filter_map(|line| line.split_once(" = "))
            .collect()
    }

    fn labelled_form() -> Vec<FormField> {
        vec![
            FormField::Text {
                key: "scene",
                label: "Scene",
                placeholder: "",
            },
            FormField::Text {
                key: "from_user",
                label: "From user (login)",
                placeholder: "",
            },
            FormField::Optional {
                key: "only_live",
                label: "Only while live",
                inner: Box::new(FormField::Text {
                    key: "pattern",
                    label: "Match text",
                    placeholder: "",
                }),
            },
            FormField::UnitAmount {
                key: "amount",
                label: "Timeout length",
                unit_key: "amount_unit",
                bounds: forge_registry::UnitAmountBounds {
                    min: 1,
                    max_base_units: 60,
                    units: &[],
                },
            },
            FormField::Text {
                key: "hint_only",
                label: " (optional)",
                placeholder: "",
            },
        ]
    }

    mod row_label {
        use super::*;

        fn hint() -> ConfigField {
            ConfigField::Hint {
                key: "cases".to_owned(),
            }
        }

        #[test]
        fn uses_label_at_row_index() {
            let labels = vec![SharedString::from("Канал")];

            assert_eq!(row_label(&labels, 0, &hint()), SharedString::from("Канал"));
        }

        #[test]
        fn falls_back_to_field_key_past_labels() {
            let labels = vec![SharedString::from("Канал")];

            assert_eq!(row_label(&labels, 1, &hint()), SharedString::from("cases"));
        }
    }

    mod form_field_label {
        use super::*;

        #[rstest]
        #[case::text("scene", Some("Scene"))]
        #[case::parenthetical_dropped("from_user", Some("From user"))]
        #[case::optional_toggle("only_live", Some("Only while live"))]
        #[case::optional_inner("pattern", Some("Match text"))]
        #[case::unit_amount("amount", Some("Timeout length"))]
        #[case::unit_amount_unit("amount_unit", Some("Timeout length"))]
        #[case::label_only_parenthetical("hint_only", None)]
        #[case::not_on_form("not_on_form", None)]
        fn names_declared_key_by_short_english_label(
            #[case] key: &str,
            #[case] expected: Option<&str>,
        ) {
            install_language(Language::En);

            assert_eq!(
                form_field_label("test.step", &labelled_form(), key).as_deref(),
                expected
            );
        }

        #[test]
        fn names_shared_optional_key_by_inner_value_field() {
            install_language(Language::En);

            assert_eq!(
                form_field_label("midi.note_on", &[midi_channel_filter()], "channel").as_deref(),
                Some("Channel")
            );
        }
    }

    mod field_label {
        use super::*;

        #[rstest]
        #[case::kind_entry("demo.step.alpha", "k1", "Kind")]
        #[case::namespace_for_other_kind("demo.step.beta", "k1", "Namespace")]
        #[case::namespace_without_kind_entry("demo.step.alpha", "k2", "Namespace")]
        #[case::global_for_other_namespace("other.step", "k2", "Global")]
        #[case::global_without_scoped_entry("demo.step.alpha", "k3", "Global")]
        #[case::descriptor_english_without_entry("demo.step.alpha", "k4", "English")]
        #[case::bare_namespace_kind("demo", "k1", "Namespace")]
        fn prefers_kind_then_namespace_then_global_then_english(
            #[case] kind_id: &str,
            #[case] key: &'static str,
            #[case] expected: &str,
        ) {
            install_ftl(PRECEDENCE_FTL);

            assert_eq!(field_label(kind_id, &text(key, "English")), expected);
        }

        #[rstest]
        #[case::kind_override(
            "core.string.regex_match",
            "into_var",
            "Змінна для результату (bool)"
        )]
        #[case::namespace_default("core.math.evaluate", "into_var", "Змінна для результату")]
        #[case::global("kick.chat", "case_sensitive", "З урахуванням регістру")]
        #[case::no_entry("kick.chat", "into_var", "English")]
        fn resolves_from_real_catalog(
            #[case] kind_id: &str,
            #[case] key: &'static str,
            #[case] expected: &str,
        ) {
            install_language(Language::Uk);

            assert_eq!(field_label(kind_id, &text(key, "English")), expected);
        }
    }

    mod config_field_labels {
        use super::*;

        #[test]
        fn optional_toggle_reads_own_copy_over_inner_value_label() {
            install_language(Language::En);
            let mut labels = Vec::new();

            config_field_labels("midi.note_on", &midi_channel_filter(), &mut labels);

            assert_eq!(
                labels,
                vec![
                    SharedString::from("Filter by channel"),
                    SharedString::from("Channel"),
                ]
            );
        }
    }

    mod field_placeholder {
        use super::*;

        #[test]
        fn keeps_empty_english_placeholder_empty_despite_kind_entry() {
            install_language(Language::En);

            assert_eq!(field_placeholder("core.args.set", "value", ""), "");
        }

        #[test]
        fn reads_kind_entry() {
            install_language(Language::Uk);

            assert_eq!(
                field_placeholder("core.args.set", "value", "hello"),
                "привіт"
            );
        }

        #[test]
        fn falls_back_to_english_without_entry() {
            install_language(Language::Uk);

            assert_eq!(field_placeholder("kick.chat", "value", "hello"), "hello");
        }
    }

    mod sender_field_helper {
        use super::*;

        #[test]
        fn shows_under_chat_send_sender() {
            assert!(sender_field_helper(CHAT_SEND_KIND_ID, SENDER_FIELD).is_some());
        }

        #[rstest]
        #[case::other_field(CHAT_SEND_KIND_ID, "message")]
        #[case::reply_sender("twitch.chat.reply", SENDER_FIELD)]
        #[case::whisper_sender("twitch.chat.send_whisper", SENDER_FIELD)]
        fn stays_hidden_elsewhere(#[case] kind: &str, #[case] key: &str) {
            assert!(sender_field_helper(kind, key).is_none());
        }
    }

    mod sender_bot_warning {
        use super::*;

        #[test]
        fn shows_for_bot_choice_on_chat_send() {
            assert!(sender_bot_warning(CHAT_SEND_KIND_ID, SENDER_FIELD, "bot").is_some());
        }

        #[rstest]
        #[case::streamer_choice(CHAT_SEND_KIND_ID, SENDER_FIELD, "streamer")]
        #[case::default_choice(CHAT_SEND_KIND_ID, SENDER_FIELD, "default")]
        #[case::other_field(CHAT_SEND_KIND_ID, "message", "bot")]
        #[case::reply_step("twitch.chat.reply", SENDER_FIELD, "bot")]
        fn stays_hidden_elsewhere(#[case] kind: &str, #[case] key: &str, #[case] selected: &str) {
            assert!(sender_bot_warning(kind, key, selected).is_none());
        }
    }

    mod catalog {
        use super::*;

        #[test]
        fn ukrainian_field_keys_match_english() {
            let keys = |source| -> BTreeSet<&str> {
                field_entries(source)
                    .into_iter()
                    .map(|(key, _)| key)
                    .collect()
            };
            let en = keys(EN_FTL);
            let uk = keys(UK_FTL);
            assert!(!en.is_empty());

            assert_eq!(
                en.symmetric_difference(&uk).collect::<Vec<_>>(),
                Vec::<&&str>::new()
            );
        }

        #[rstest]
        #[case::en(EN_FTL)]
        #[case::uk(UK_FTL)]
        fn field_values_carry_no_long_dashes(#[case] source: &str) {
            for (key, value) in field_entries(source) {
                assert!(
                    !value.contains(['\u{2014}', '\u{2013}', '\u{2012}', '\u{2015}']),
                    "{key} = {value}"
                );
            }
        }

        #[tokio::test]
        async fn every_scoped_entry_names_registered_kind_or_namespace() {
            let (triggers, sub_actions) = every_registry_entry().await;
            let scopes: BTreeSet<String> = triggers
                .all()
                .map(|descriptor| descriptor.id().to_owned())
                .chain(sub_actions.all().map(|runner| runner.id().to_owned()))
                .flat_map(|kind_id| {
                    let namespace = kind_id.split('.').next().unwrap_or_default().to_owned();
                    [kind_id.replace('.', "_"), namespace]
                })
                .collect();
            let orphans: Vec<&str> = [EN_FTL, UK_FTL]
                .into_iter()
                .flat_map(field_entries)
                .map(|(key, _)| key)
                .filter(|key| {
                    [LABEL_PREFIX, OPTIONAL_PREFIX, PLACEHOLDER_PREFIX]
                        .iter()
                        .find_map(|prefix| key.strip_prefix(prefix))
                        .and_then(|scoped| scoped.split_once("__"))
                        .is_some_and(|(scope, _)| !scopes.contains(scope))
                })
                .collect();
            assert!(
                orphans.is_empty(),
                "{} field copy entries name no registered kind: {orphans:#?}",
                orphans.len()
            );
        }

        #[tokio::test]
        async fn every_registered_field_has_ukrainian_copy() {
            let fields = every_registry_field().await;
            install_language(Language::Uk);
            let untranslated: Vec<String> = fields
                .iter()
                .filter(|field| !field.has_bundle_copy())
                .map(|field| {
                    let kind = if field.is_trigger { "trigger" } else { "step" };
                    format!("{kind} {}", field.describe())
                })
                .collect();
            assert!(
                untranslated.is_empty(),
                "{} fields without uk copy: {untranslated:#?}",
                untranslated.len()
            );
        }

        #[tokio::test]
        async fn english_label_matches_descriptor_label() {
            let fields = every_registry_field().await;
            install_language(Language::En);
            let mismatched: Vec<String> = fields
                .iter()
                .filter_map(|field| {
                    let english = field.spec.label();
                    let resolved = field_label(&field.kind_id, &field.spec);
                    let reworded = INTENTIONAL_EN_REWORDINGS.contains(&(
                        field.namespace(),
                        english,
                        resolved.as_str(),
                    ));
                    (!reworded && resolved.to_lowercase() != english.to_lowercase())
                        .then(|| format!("{}: {english:?} -> {resolved:?}", field.describe()))
                })
                .collect();
            assert!(
                mismatched.is_empty(),
                "{} mismatches: {mismatched:#?}",
                mismatched.len()
            );
        }

        #[tokio::test]
        async fn english_placeholder_matches_descriptor_placeholder() {
            let fields = every_registry_field().await;
            install_language(Language::En);
            let mismatched: Vec<String> = fields
                .iter()
                .filter_map(|field| match &field.spec {
                    FormField::Text { placeholder, .. } => {
                        let resolved =
                            field_placeholder(&field.kind_id, field.spec.key(), placeholder);
                        (resolved != *placeholder).then(|| {
                            format!("{}: {placeholder:?} -> {resolved:?}", field.describe())
                        })
                    }
                    _ => None,
                })
                .collect();
            assert!(mismatched.is_empty(), "{mismatched:#?}");
        }
    }
}
