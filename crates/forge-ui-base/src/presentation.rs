use forge_bus::DateNamesHandle;
use forge_components::{
    CatalogLanguage, DisplayFormatChoices, Region, install_process_display_formats,
};
use forge_storage::Language;
use forge_types::{NamesLanguage, Shared};
use gpui::{App, Global};

pub const ANONYMOUS_DONOR_KEY: &str = "donation_anonymous_donor";

pub fn catalog_language(lang: Language) -> CatalogLanguage {
    match lang {
        Language::En => CatalogLanguage::En,
        Language::Uk => CatalogLanguage::Uk,
    }
}

pub fn date_names_language(lang: Language) -> NamesLanguage {
    catalog_language(lang).names_language()
}

pub struct LocaleState {
    pub language: Language,
    pub formats: DisplayFormatChoices,
}

impl Global for LocaleState {}

pub struct LanguageSinks<'a> {
    pub install_catalogs: fn(Language),
    pub anonymous_donor: &'a Shared<String>,
    pub date_names: &'a DateNamesHandle,
}

fn locale_state(cx: &mut App) -> &mut LocaleState {
    if !cx.has_global::<LocaleState>() {
        seed_presentation(cx);
    }
    cx.global_mut::<LocaleState>()
}

pub fn seed_presentation(cx: &mut App) {
    let language = Language::default();
    cx.set_global(LocaleState {
        language,
        formats: DisplayFormatChoices::following(Region::for_language(catalog_language(language))),
    });
}

pub fn install_presentation(language: Language, formats: DisplayFormatChoices, cx: &mut App) {
    install_process_display_formats(formats.resolve());
    cx.set_global(LocaleState { language, formats });
}

pub fn apply_language(language: Language, sinks: LanguageSinks<'_>, cx: &mut App) {
    (sinks.install_catalogs)(language);
    sinks
        .anonymous_donor
        .store(forge_components::tr!(ANONYMOUS_DONOR_KEY));
    sinks.date_names.set_language(date_names_language(language));
    locale_state(cx).language = language;
}

pub fn apply_display_formats(formats: DisplayFormatChoices, cx: &mut App) {
    install_process_display_formats(formats.resolve());
    locale_state(cx).formats = formats;
}

pub fn active_names_language(cx: &App) -> NamesLanguage {
    cx.try_global::<LocaleState>()
        .map(|active| date_names_language(active.language))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use forge_storage::Language;
    use rstest::rstest;

    use super::date_names_language;

    #[rstest]
    #[case::en(Language::En)]
    #[case::uk(Language::Uk)]
    fn date_names_language_matches_ui_language_code(#[case] lang: Language) {
        assert_eq!(date_names_language(lang).code(), lang.to_string());
    }
}
