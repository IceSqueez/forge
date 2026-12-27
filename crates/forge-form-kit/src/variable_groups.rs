use crate::variant_kind_color::variant_kind_color;
use forge_components::{ForgePalette, VariableEntry, VariableFormat, VariableGroup, tr};
use forge_registry::{ScopeOrigin, ScopedVariable};
use forge_types::{DatePattern, NamesLanguage, PatternZone, VariantKind, datetime_to_text};
use time::OffsetDateTime;

const UK_DATETIME_PRESETS: [&str; 4] = ["d MMMM, HH:mm", "HH:mm", "dd.MM.yyyy", "d MMMM"];
const EN_DATETIME_PRESETS: [&str; 4] = ["MMMM d, HH:mm", "HH:mm", "MM/dd/yyyy", "d MMMM"];

fn datetime_presets(language: NamesLanguage) -> [&'static str; 4] {
    match language {
        NamesLanguage::Uk => UK_DATETIME_PRESETS,
        NamesLanguage::En => EN_DATETIME_PRESETS,
    }
}

fn datetime_formats(
    name: &str,
    language: NamesLanguage,
    now: OffsetDateTime,
) -> Vec<VariableFormat> {
    let plain = VariableFormat {
        pattern: None,
        preview: datetime_to_text(&now).into(),
        token: format!("%{name}%").into(),
    };
    let presets = datetime_presets(language)
        .into_iter()
        .filter_map(|pattern| {
            let parsed = DatePattern::parse(pattern).ok()?;
            Some(VariableFormat {
                pattern: Some(pattern.into()),
                preview: parsed.format(now, PatternZone::Local, language).into(),
                token: format!("%{name}:{pattern}%").into(),
            })
        });
    std::iter::once(plain).chain(presets).collect()
}

pub fn variable_groups(
    scope: &[ScopedVariable],
    language: NamesLanguage,
    now: OffsetDateTime,
    palette: &ForgePalette,
) -> Vec<VariableGroup> {
    let sections = [
        (
            tr!("actions_var_picker_group_trigger"),
            Section::AllTriggers,
        ),
        (
            tr!("actions_var_picker_group_some_triggers"),
            Section::SomeTriggers,
        ),
        (tr!("actions_var_picker_group_steps"), Section::EarlierSteps),
        (tr!("actions_var_picker_group_loop"), Section::Loop),
    ];
    sections
        .into_iter()
        .filter_map(|(title, section)| {
            let entries: Vec<VariableEntry> = scope
                .iter()
                .filter(|variable| Section::of(variable) == section)
                .map(|variable| variable_entry(variable, language, now, palette))
                .collect();
            (!entries.is_empty()).then(|| VariableGroup {
                title: title.into(),
                entries,
            })
        })
        .collect()
}

#[derive(PartialEq)]
enum Section {
    AllTriggers,
    SomeTriggers,
    EarlierSteps,
    Loop,
}

impl Section {
    fn of(variable: &ScopedVariable) -> Self {
        match variable.origin {
            ScopeOrigin::Trigger if variable.some_triggers_only => Self::SomeTriggers,
            ScopeOrigin::Trigger => Self::AllTriggers,
            ScopeOrigin::EarlierStep => Self::EarlierSteps,
            ScopeOrigin::EnclosingBody => Self::Loop,
        }
    }
}

fn variable_entry(
    variable: &ScopedVariable,
    language: NamesLanguage,
    now: OffsetDateTime,
    palette: &ForgePalette,
) -> VariableEntry {
    let formats = if variable.kind == Some(VariantKind::Datetime) {
        datetime_formats(&variable.name, language, now)
    } else {
        Vec::new()
    };
    VariableEntry {
        name: variable.name.clone().into(),
        token: format!("%{}%", variable.name).into(),
        tag: variable
            .kind
            .map(|kind| (kind.label().into(), variant_kind_color(kind, palette))),
        formats,
    }
}

#[cfg(test)]
mod tests {
    use forge_components::FORGE_DEFAULT;
    use forge_storage::Language;
    use gpui::SharedString;
    use rstest::rstest;

    use super::*;

    const FIXED_INSTANT_UNIX: i64 = 1_773_568_800;

    fn fixed_instant() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(FIXED_INSTANT_UNIX).unwrap()
    }

    fn scoped(
        name: &str,
        kind: Option<VariantKind>,
        origin: ScopeOrigin,
        some_triggers_only: bool,
    ) -> ScopedVariable {
        ScopedVariable {
            name: name.to_owned(),
            kind,
            origin,
            some_triggers_only,
        }
    }

    fn tokens(formats: &[VariableFormat]) -> Vec<String> {
        formats
            .iter()
            .map(|format| format.token.to_string())
            .collect()
    }

    fn groups(scope: &[ScopedVariable]) -> Vec<VariableGroup> {
        crate::test_support::install_language(Language::En);
        variable_groups(scope, NamesLanguage::En, fixed_instant(), &FORGE_DEFAULT)
    }

    fn titles(groups: &[VariableGroup]) -> Vec<String> {
        groups.iter().map(|group| group.title.to_string()).collect()
    }

    fn only_entry(kind: Option<VariantKind>) -> VariableEntry {
        let scope = [scoped("value", kind, ScopeOrigin::EarlierStep, false)];
        groups(&scope)[0].entries[0].clone()
    }

    mod datetime_presets {
        use super::*;

        #[rstest]
        #[case::en(NamesLanguage::En)]
        #[case::uk(NamesLanguage::Uk)]
        fn parse_as_date_patterns(#[case] language: NamesLanguage) {
            for preset in datetime_presets(language) {
                assert!(DatePattern::parse(preset).is_ok(), "{preset:?}");
            }
        }
    }

    mod datetime_formats {
        use super::*;

        #[rstest]
        #[case::en(
            NamesLanguage::En,
            [
                "%stamp%",
                "%stamp:MMMM d, HH:mm%",
                "%stamp:HH:mm%",
                "%stamp:MM/dd/yyyy%",
                "%stamp:d MMMM%",
            ]
        )]
        #[case::uk(
            NamesLanguage::Uk,
            [
                "%stamp%",
                "%stamp:d MMMM, HH:mm%",
                "%stamp:HH:mm%",
                "%stamp:dd.MM.yyyy%",
                "%stamp:d MMMM%",
            ]
        )]
        fn lead_with_plain_token_then_language_presets(
            #[case] language: NamesLanguage,
            #[case] expected: [&str; 5],
        ) {
            let formats = datetime_formats("stamp", language, fixed_instant());

            assert_eq!(tokens(&formats), expected);
        }

        #[test]
        fn plain_row_previews_stored_text_without_pattern() {
            let formats = datetime_formats("stamp", NamesLanguage::En, fixed_instant());

            assert_eq!(
                (formats[0].pattern.clone(), formats[0].preview.to_string()),
                (None, "2026-03-15T10:00:00Z".to_owned())
            );
        }

        #[rstest]
        #[case::en(NamesLanguage::En)]
        #[case::uk(NamesLanguage::Uk)]
        fn preset_row_previews_own_pattern(#[case] language: NamesLanguage) {
            let formats = datetime_formats("stamp", language, fixed_instant());

            for format in &formats[1..] {
                let pattern = format.pattern.clone().unwrap();
                let expected = DatePattern::parse(&pattern).unwrap().format(
                    fixed_instant(),
                    PatternZone::Local,
                    language,
                );
                assert_eq!(format.preview.to_string(), expected, "{pattern}");
            }
        }

        #[rstest]
        #[case::en(NamesLanguage::En, "March")]
        #[case::uk(NamesLanguage::Uk, "березня")]
        fn month_name_preview_follows_names_language(
            #[case] language: NamesLanguage,
            #[case] month: &str,
        ) {
            let preview = datetime_formats("stamp", language, fixed_instant())
                .into_iter()
                .find(|format| format.pattern.as_deref() == Some("d MMMM"))
                .map(|format| format.preview.to_string())
                .unwrap();

            assert!(preview.ends_with(month), "{preview}");
        }
    }

    mod variable_groups {
        use super::*;

        #[test]
        fn follow_section_order_regardless_of_scope_order() {
            let scope = [
                scoped("index", None, ScopeOrigin::EnclosingBody, false),
                scoped("made", None, ScopeOrigin::EarlierStep, false),
                scoped("partial", None, ScopeOrigin::Trigger, true),
                scoped("user", None, ScopeOrigin::Trigger, false),
            ];

            assert_eq!(
                titles(&groups(&scope)),
                ["Trigger", "Only some triggers", "Earlier steps", "Loop"]
            );
        }

        #[test]
        fn leave_out_section_without_variables() {
            let scope = [scoped("made", None, ScopeOrigin::EarlierStep, false)];

            assert_eq!(titles(&groups(&scope)), ["Earlier steps"]);
        }

        #[test]
        fn tag_typed_entry_with_kind_label_in_kind_color() {
            assert_eq!(
                only_entry(Some(VariantKind::Int)).tag,
                Some((
                    SharedString::from("INT"),
                    variant_kind_color(VariantKind::Int, &FORGE_DEFAULT),
                ))
            );
        }

        #[test]
        fn leave_untyped_entry_untagged() {
            assert_eq!(only_entry(None).tag, None);
        }

        #[test]
        fn open_format_submenu_for_datetime_entry() {
            assert!(!only_entry(Some(VariantKind::Datetime)).formats.is_empty());
        }

        #[rstest]
        #[case::string(Some(VariantKind::String))]
        #[case::untyped(None)]
        fn offer_no_format_submenu_for_non_datetime_entry(#[case] kind: Option<VariantKind>) {
            assert!(only_entry(kind).formats.is_empty());
        }
    }
}
