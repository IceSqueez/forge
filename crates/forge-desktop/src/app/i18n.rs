use std::sync::Arc;

use fluent_langneg::{NegotiationStrategy, negotiate_languages};
use forge_components::{DisplayFormatChoices, Region};
use forge_storage::settings::core_settings::{LANGUAGE, REGION};
use forge_storage::{
    Language, SettingsRepo, read_stored_setting, stored_display_formats, write_setting,
};
use unic_langid::LanguageIdentifier;

use forge_ui_base::catalog_language;

const EN_MAIN_FTL: &str = include_str!("../../locales/en/main.ftl");
const UK_MAIN_FTL: &str = include_str!("../../locales/uk/main.ftl");

const fn main_ftl(lang: Language) -> &'static str {
    match lang {
        Language::En => EN_MAIN_FTL,
        Language::Uk => UK_MAIN_FTL,
    }
}

pub(crate) fn app_catalogs(lang: Language) -> Vec<&'static str> {
    [
        main_ftl(lang),
        forge_ui_base::locale_fragment(lang),
        forge_binding_capture::locale_fragment(lang),
        forge_integration_presence::locale_fragment(lang),
        forge_form_kit::locale_fragment(lang),
        forge_server_console::locale_fragment(lang),
        forge_run_kit::locale_fragment(lang),
        forge_automation_data::locale_fragment(lang),
        forge_maintenance::locale_fragment(lang),
        forge_audio_screens::locale_fragment(lang),
        forge_triggers::locale_fragment(lang),
        forge_actions::locale_fragment(lang),
        forge_audience_screens::locale_fragment(lang),
        forge_overlay_designer::locale_fragment(lang),
        forge_integration_screens::locale_fragment(lang),
        forge_settings::locale_fragment(lang),
    ]
    .into_iter()
    .chain(crate::app::message_catalogs::fragments(lang))
    .collect()
}

fn negotiate_os_locale() -> Option<Language> {
    let os_locale = sys_locale::get_locale()?;
    let requested: Vec<LanguageIdentifier> = os_locale
        .parse::<LanguageIdentifier>()
        .map(|l| vec![l])
        .unwrap_or_default();
    if requested.is_empty() {
        return None;
    }
    let en: LanguageIdentifier = "en".parse().unwrap_or_default();
    let uk: LanguageIdentifier = "uk".parse().unwrap_or_default();
    let available = vec![en.clone(), uk];
    let negotiated = negotiate_languages(
        &requested,
        &available,
        Some(&en),
        NegotiationStrategy::Filtering,
    );
    match negotiated.first().map(|l| l.to_string()).as_deref() {
        Some("uk") => Some(Language::Uk),
        _ => None,
    }
}

pub(crate) async fn resolve_startup_language(
    settings: Arc<dyn SettingsRepo>,
) -> (Language, Option<Language>) {
    match read_stored_setting(settings.as_ref(), &LANGUAGE).await {
        Ok(Some(s)) => {
            let lang = s.parse::<Language>().unwrap_or(Language::En);
            (lang, None)
        }
        Ok(None) => {
            let detected = negotiate_os_locale().unwrap_or(Language::En);
            (detected, Some(detected))
        }
        Err(e) => {
            tracing::warn!(error = %e, "failed to read language setting; defaulting to en");
            (Language::En, None)
        }
    }
}

fn startup_region(os_locale: Option<&str>, lang: Language) -> Region {
    os_locale
        .and_then(Region::from_locale_tag)
        .unwrap_or_else(|| Region::for_language(catalog_language(lang)))
}

pub(crate) async fn resolve_startup_display_formats(
    settings: &dyn SettingsRepo,
    lang: Language,
) -> DisplayFormatChoices {
    let language_region = Region::for_language(catalog_language(lang));
    let stored = match stored_display_formats(settings).await {
        Ok(stored) => stored,
        Err(e) => {
            tracing::warn!(error = %e, "failed to read display format settings; following the language region");
            return DisplayFormatChoices::following(language_region);
        }
    };
    let region = match stored.region.as_deref() {
        Some(code) => Region::from_code(code).unwrap_or(language_region),
        None => {
            let detected = startup_region(sys_locale::get_locale().as_deref(), lang);
            if let Err(e) =
                write_setting(settings, &REGION, &Some(detected.code().to_owned())).await
            {
                tracing::warn!(error = %e, "failed to persist the detected region");
            }
            detected
        }
    };
    DisplayFormatChoices::from_stored(
        Some(region.code()),
        stored.date_format.as_deref(),
        stored.time_format.as_deref(),
        stored.first_day_of_week.as_deref(),
        language_region,
    )
}

pub(crate) fn message_in(lang: Language, key: &str) -> String {
    forge_components::resolve_in_language(catalog_language(lang), &app_catalogs(lang), key)
}

pub(crate) fn install_os_default() {
    install_process_language(negotiate_os_locale().unwrap_or(Language::En));
}

pub(crate) fn install_process_language(lang: Language) {
    forge_components::install_process_language(catalog_language(lang), &app_catalogs(lang));
}

#[cfg(test)]
pub(crate) fn install_language(lang: Language) {
    forge_ui_base::install_integration_declarations(forge_host::declarations());
    forge_components::install_thread_language(catalog_language(lang), &app_catalogs(lang));
}

#[cfg(test)]
mod tests {
    use forge_components::{
        ClockStyle, DateFormatChoice, FirstWeekday, FormatChoice, FormatOption,
    };
    use forge_components::{TrArgs, tr_lookup};
    use forge_storage::settings::core_settings::{DATE_FORMAT, TIME_FORMAT};
    use forge_storage::test_support::{MemorySettings, StoredSettingRow};
    use forge_storage::{RowClasses, SettingDisclosure, SettingPortability};
    use rstest::rstest;

    use super::*;
    use crate::test_support::test_backend;
    use forge_ui_base::date_names_language;

    #[rstest]
    #[case::en(Language::En)]
    #[case::uk(Language::Uk)]
    fn date_names_language_matches_ui_language_code(#[case] lang: Language) {
        assert_eq!(date_names_language(lang).code(), lang.to_string());
    }

    #[rstest]
    #[case::known_os_region_over_uk(Some("de_DE.UTF-8"), Language::Uk, Region::Germany)]
    #[case::known_os_region_over_en(Some("en-GB"), Language::En, Region::UnitedKingdom)]
    #[case::unknown_os_region_follows_uk(Some("en_NZ.UTF-8"), Language::Uk, Region::Ukraine)]
    #[case::posix_locale_follows_en(Some("C"), Language::En, Region::UnitedStates)]
    #[case::language_only_locale_follows_uk(Some("uk"), Language::Uk, Region::Ukraine)]
    #[case::no_os_locale_follows_en(None, Language::En, Region::UnitedStates)]
    #[case::no_os_locale_follows_uk(None, Language::Uk, Region::Ukraine)]
    fn startup_region_prefers_known_os_locale_region_over_ui_language(
        #[case] os_locale: Option<&str>,
        #[case] lang: Language,
        #[case] expected: Region,
    ) {
        assert_eq!(startup_region(os_locale, lang), expected);
    }

    mod startup_display_formats {
        use super::*;

        #[tokio::test]
        async fn reads_stored_choices_back_without_rewriting_region() {
            let (settings, mut writes) = test_backend();
            settings.seed_raw(&REGION, "gb");
            settings.seed_raw(&DATE_FORMAT, "ymd");
            settings.seed_raw(&TIME_FORMAT, "bogus");

            let choices =
                resolve_startup_display_formats(settings.settings_repo().as_ref(), Language::Uk)
                    .await;

            assert_eq!(
                (choices, writes.try_recv().ok()),
                (
                    DisplayFormatChoices {
                        region: Region::UnitedKingdom,
                        date_format: FormatChoice::Fixed(DateFormatChoice::YearMonthDay),
                        clock: FormatChoice::RegionDefault,
                        first_day: FormatChoice::RegionDefault,
                    },
                    None,
                )
            );
        }

        #[tokio::test]
        async fn follows_ui_language_region_when_stored_region_is_unknown() {
            let (settings, _writes) = test_backend();
            settings.seed_raw(&REGION, "ZZ");

            let choices =
                resolve_startup_display_formats(settings.settings_repo().as_ref(), Language::Uk)
                    .await;

            assert_eq!(choices, DisplayFormatChoices::following(Region::Ukraine));
        }

        #[tokio::test]
        async fn stores_first_run_region_once_for_next_start() {
            let (settings, mut writes) = test_backend();

            let first =
                resolve_startup_display_formats(settings.settings_repo().as_ref(), Language::En)
                    .await;
            let stored = writes.try_recv().ok();
            let second =
                resolve_startup_display_formats(settings.settings_repo().as_ref(), Language::Uk)
                    .await;

            assert_eq!(
                (stored, second, writes.try_recv().ok()),
                (
                    Some((REGION.name().to_owned(), first.region.code().to_owned())),
                    first,
                    None,
                )
            );
        }

        #[tokio::test]
        async fn stamps_first_run_region_portable_verbatim() {
            let settings = MemorySettings::new();

            let choices = resolve_startup_display_formats(&settings, Language::En).await;

            assert_eq!(
                settings.rows(),
                vec![StoredSettingRow {
                    key: REGION.name().to_owned(),
                    value: choices.region.code().to_owned(),
                    classes: RowClasses {
                        portability: SettingPortability::Portable,
                        disclosure: SettingDisclosure::Verbatim,
                    },
                }]
            );
        }

        #[tokio::test]
        async fn follows_ui_language_region_when_settings_are_unreadable() {
            let settings = MemorySettings::new();
            settings.fail_reads(true);
            settings.fail_writes(true);

            let choices = resolve_startup_display_formats(&settings, Language::Uk).await;

            assert_eq!(choices, DisplayFormatChoices::following(Region::Ukraine));
        }
    }

    #[rstest]
    #[case::en(Language::En)]
    #[case::uk(Language::Uk)]
    fn every_region_clock_weekday_name_resolves(#[case] lang: Language) {
        let keys = Region::ALL
            .map(Region::name_key)
            .into_iter()
            .chain(ClockStyle::ALL.iter().map(|clock| clock.label_key()))
            .chain(FirstWeekday::ALL.iter().map(|day| day.label_key()));
        for key in keys {
            assert_ne!(message_in(lang, key), key, "{key}");
        }
    }

    mod step_count_copy {
        use super::*;

        const COUNTED_KEYS: [(&str, &str); 4] = [
            ("action_editor_sub_count", ""),
            ("action_editor_sub_actions_count", ""),
            ("action_editor_picker_sub_count", "· "),
            ("event_feed_step_count", ""),
        ];

        fn resolved(key: &str, count: i64) -> String {
            let args = TrArgs::new().set("count", count);
            tr_lookup(key, Some(&args)).replace(crate::test_support::FORMAT_ISOLATES, "")
        }

        #[rstest]
        #[case::zero(0, "0 steps")]
        #[case::one(1, "1 step")]
        #[case::two(2, "2 steps")]
        #[case::twenty_one(21, "21 steps")]
        fn picks_english_plural_form(#[case] count: i64, #[case] expected: &str) {
            install_language(Language::En);
            for (key, prefix) in COUNTED_KEYS {
                assert_eq!(resolved(key, count), format!("{prefix}{expected}"), "{key}");
            }
        }

        #[rstest]
        #[case::zero(0, "0 кроків")]
        #[case::one(1, "1 крок")]
        #[case::few(2, "2 кроки")]
        #[case::many(5, "5 кроків")]
        #[case::teen(11, "11 кроків")]
        #[case::twenty_one(21, "21 крок")]
        fn picks_ukrainian_plural_form(#[case] count: i64, #[case] expected: &str) {
            install_language(Language::Uk);
            for (key, prefix) in COUNTED_KEYS {
                assert_eq!(resolved(key, count), format!("{prefix}{expected}"), "{key}");
            }
        }
    }
}
