use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use forge_components::{contains_folded, tr, tr_find, ui_names_language};
use forge_speech_types::{LanguageCode, TtsVoice, VoiceGender};
use forge_types::NamesLanguage;

use forge_form_kit::alphabet_key;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum GenderFilter {
    #[default]
    All,
    Male,
    Female,
}

impl GenderFilter {
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::Male, Self::Female];

    pub(crate) fn label(self) -> String {
        match self {
            Self::All => tr!("tts_engines_voices_gender_all"),
            Self::Male => tr!("tts_engines_voices_gender_male"),
            Self::Female => tr!("tts_engines_voices_gender_female"),
        }
    }

    fn accepts(self, gender: &VoiceGender) -> bool {
        match self {
            Self::All => true,
            Self::Male => *gender == VoiceGender::Male,
            Self::Female => *gender == VoiceGender::Female,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct VoiceFilter {
    pub(crate) folded_name: String,
    pub(crate) language: Option<String>,
    pub(crate) gender: GenderFilter,
}

impl VoiceFilter {
    fn accepts(&self, voice: &TtsVoice) -> bool {
        self.gender.accepts(&voice.gender) && contains_folded(&voice.name, &self.folded_name)
    }
}

#[derive(Debug)]
pub(crate) struct VoiceLanguage {
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) count: usize,
}

#[derive(Debug)]
pub(crate) struct VoiceGroup {
    pub(crate) name: String,
    voice_indices: Vec<usize>,
}

impl VoiceGroup {
    pub(crate) fn count(&self) -> usize {
        self.voice_indices.len()
    }
}

pub(crate) struct VoiceListing {
    catalog: Arc<Vec<TtsVoice>>,
    pub(crate) engine_total: usize,
    pub(crate) languages: Vec<VoiceLanguage>,
    pub(crate) selected_language: Option<String>,
    pub(crate) groups: Vec<VoiceGroup>,
}

impl VoiceListing {
    fn derive(
        catalog: Arc<Vec<TtsVoice>>,
        engine_id: &str,
        filter: &VoiceFilter,
        language_name: impl Fn(&str) -> String,
    ) -> Self {
        let mut by_language: BTreeMap<String, Vec<(usize, &TtsVoice)>> = BTreeMap::new();
        for (index, voice) in catalog.iter().enumerate() {
            if voice.engine_id.0 == engine_id {
                by_language
                    .entry(language_key(&voice.locale))
                    .or_default()
                    .push((index, voice));
            }
        }

        let mut languages: Vec<VoiceLanguage> = by_language
            .iter()
            .map(|(key, voices)| VoiceLanguage {
                name: language_name(key),
                key: key.clone(),
                count: voices.len(),
            })
            .collect();
        languages.sort_by_cached_key(|language| alphabet_key(&language.name));

        let selected_language = filter
            .language
            .clone()
            .filter(|key| by_language.contains_key(key));
        let groups = languages
            .iter()
            .filter(|language| {
                selected_language
                    .as_ref()
                    .is_none_or(|selected| *selected == language.key)
            })
            .filter_map(|language| {
                let mut matching: Vec<(usize, &TtsVoice)> = by_language
                    .get(&language.key)?
                    .iter()
                    .copied()
                    .filter(|(_, voice)| filter.accepts(voice))
                    .collect();
                matching.sort_by_cached_key(|(_, voice)| alphabet_key(&voice.name));
                (!matching.is_empty()).then(|| VoiceGroup {
                    name: language.name.clone(),
                    voice_indices: matching.into_iter().map(|(index, _)| index).collect(),
                })
            })
            .collect();

        let engine_total = languages.iter().map(|language| language.count).sum();
        Self {
            engine_total,
            languages,
            selected_language,
            groups,
            catalog,
        }
    }

    pub(crate) fn voices_of<'a>(
        &'a self,
        group: &'a VoiceGroup,
    ) -> impl Iterator<Item = &'a TtsVoice> {
        group
            .voice_indices
            .iter()
            .filter_map(|index| self.catalog.get(*index))
    }

    pub(crate) fn selected_language_name(&self) -> Option<&str> {
        let selected = self.selected_language.as_ref()?;
        self.languages
            .iter()
            .find(|language| language.key == *selected)
            .map(|language| language.name.as_str())
    }
}

fn language_key(locale: &str) -> String {
    LanguageCode::from_locale(locale)
        .map_or_else(|| locale.to_owned(), |language| language.to_string())
}

fn language_display_name(key: &str) -> String {
    if key.is_empty() {
        return tr!("tts_voice_language_unset");
    }
    tr_find(&format!("tts_language_{key}"), None).unwrap_or_else(|| key.to_owned())
}

struct CachedListing {
    engine_id: String,
    filter: VoiceFilter,
    names_language: NamesLanguage,
    listing: Rc<VoiceListing>,
}

impl CachedListing {
    fn is_for(
        &self,
        catalog: &Arc<Vec<TtsVoice>>,
        engine_id: &str,
        filter: &VoiceFilter,
        names_language: NamesLanguage,
    ) -> bool {
        Arc::ptr_eq(&self.listing.catalog, catalog)
            && self.engine_id == engine_id
            && self.filter == *filter
            && self.names_language == names_language
    }
}

#[derive(Default)]
pub(crate) struct VoiceListingCache {
    cached: Option<CachedListing>,
}

impl VoiceListingCache {
    pub(crate) fn listing(
        &mut self,
        catalog: &Arc<Vec<TtsVoice>>,
        engine_id: &str,
        filter: &VoiceFilter,
    ) -> Rc<VoiceListing> {
        self.listing_named(
            catalog,
            engine_id,
            filter,
            ui_names_language(),
            language_display_name,
        )
    }

    fn listing_named(
        &mut self,
        catalog: &Arc<Vec<TtsVoice>>,
        engine_id: &str,
        filter: &VoiceFilter,
        names_language: NamesLanguage,
        language_name: impl Fn(&str) -> String,
    ) -> Rc<VoiceListing> {
        if let Some(cached) = &self.cached
            && cached.is_for(catalog, engine_id, filter, names_language)
        {
            return Rc::clone(&cached.listing);
        }
        let listing = Rc::new(VoiceListing::derive(
            Arc::clone(catalog),
            engine_id,
            filter,
            language_name,
        ));
        self.cached = Some(CachedListing {
            engine_id: engine_id.to_owned(),
            filter: filter.clone(),
            names_language,
            listing: Rc::clone(&listing),
        });
        listing
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use forge_speech_types::{EngineId, VoiceId};
    use forge_storage::Language;
    use rstest::rstest;

    use crate::test_support::install_language;

    use super::*;

    const ENGINE: &str = "nsspeech";

    fn voice(engine: &str, name: &str, locale: &str, gender: VoiceGender) -> TtsVoice {
        TtsVoice {
            id: VoiceId(format!("{engine}.{name}")),
            name: name.to_owned(),
            locale: locale.to_owned(),
            gender,
            engine_id: EngineId(engine.to_owned()),
            is_neural: false,
            sample_rate_hint: 22_050,
        }
    }

    fn catalog() -> Arc<Vec<TtsVoice>> {
        Arc::new(vec![
            voice(ENGINE, "Samantha", "en-US", VoiceGender::Female),
            voice(ENGINE, "Daniel", "en-GB", VoiceGender::Male),
            voice(ENGINE, "Леся", "uk-UA", VoiceGender::Female),
            voice(ENGINE, "Fred", "en_US", VoiceGender::Neutral),
            voice(ENGINE, "Ting", "cmn-CN", VoiceGender::Female),
            voice("piper", "Amy", "en-US", VoiceGender::Female),
        ])
    }

    fn name_of(key: &str) -> String {
        match key {
            "en" => "English".to_owned(),
            "uk" => "Ukrainian".to_owned(),
            raw => raw.to_owned(),
        }
    }

    fn shown(listing: &VoiceListing) -> Vec<(String, Vec<String>)> {
        listing
            .groups
            .iter()
            .map(|group| {
                (
                    group.name.clone(),
                    listing
                        .voices_of(group)
                        .map(|voice| voice.name.clone())
                        .collect(),
                )
            })
            .collect()
    }

    fn filtered(query: &str, language: Option<&str>, gender: GenderFilter) -> VoiceFilter {
        VoiceFilter {
            folded_name: query.to_lowercase(),
            language: language.map(str::to_owned),
            gender,
        }
    }

    fn groups(expected: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        expected
            .iter()
            .map(|(group, names)| {
                (
                    (*group).to_owned(),
                    names.iter().map(|name| (*name).to_owned()).collect(),
                )
            })
            .collect()
    }

    const UNKNOWN: (&str, &[&str]) = ("cmn-CN", &["Ting"]);
    const ENGLISH: (&str, &[&str]) = ("English", &["Daniel", "Fred", "Samantha"]);
    const UKRAINIAN: (&str, &[&str]) = ("Ukrainian", &["Леся"]);

    mod derive {
        use super::*;

        #[rstest]
        #[case::no_filter_shows_engine_alphabetically(
            filtered("", None, GenderFilter::All),
            vec![UNKNOWN, ENGLISH, UKRAINIAN]
        )]
        #[case::name_folds_latin_case(
            filtered("SAMA", None, GenderFilter::All),
            vec![("English", &["Samantha"][..])]
        )]
        #[case::name_folds_cyrillic_case(filtered("ЛЕС", None, GenderFilter::All), vec![UKRAINIAN])]
        #[case::language_merges_regions(filtered("", Some("en"), GenderFilter::All), vec![ENGLISH])]
        #[case::male_hides_neutral(
            filtered("", None, GenderFilter::Male),
            vec![("English", &["Daniel"][..])]
        )]
        #[case::female_hides_neutral(
            filtered("", None, GenderFilter::Female),
            vec![UNKNOWN, ("English", &["Samantha"][..]), UKRAINIAN]
        )]
        #[case::name_language_and_gender_combine(
            filtered("a", Some("en"), GenderFilter::Male),
            vec![("English", &["Daniel"][..])]
        )]
        #[case::contradicting_filters_match_nothing(
            filtered("Леся", Some("en"), GenderFilter::All),
            vec![]
        )]
        #[case::language_engine_lacks_is_dropped(
            filtered("", Some("fr"), GenderFilter::All),
            vec![UNKNOWN, ENGLISH, UKRAINIAN]
        )]
        fn groups_matching_voices(
            #[case] filter: VoiceFilter,
            #[case] expected: Vec<(&str, &[&str])>,
        ) {
            let listing = VoiceListing::derive(catalog(), ENGINE, &filter, name_of);

            assert_eq!(shown(&listing), groups(&expected));
        }

        fn listing_of_names(unsorted: &[&'static str]) -> VoiceListing {
            let named: BTreeMap<String, &str> = (b'a'..)
                .zip(unsorted.iter().copied())
                .map(|(letter, name)| (format!("x{}", char::from(letter)), name))
                .collect();
            let voices: Vec<TtsVoice> = named
                .keys()
                .map(|code| voice(ENGINE, "Voice", code, VoiceGender::Male))
                .collect();
            VoiceListing::derive(Arc::new(voices), ENGINE, &VoiceFilter::default(), |key| {
                named
                    .get(key)
                    .map(|name| (*name).to_owned())
                    .unwrap_or_default()
            })
        }

        const UKRAINIAN_UNSORTED: &[&str] = &[
            "Японська",
            "Італійська",
            "Китайська",
            "Іспанська",
            "Ісландська",
            "Ґуджараті",
            "Естонська",
            "Їдиш",
            "Йорданська",
            "Євейська",
            "Грецька",
            "Жемайтська",
            "Ірландська",
        ];
        const UKRAINIAN_SORTED: &[&str] = &[
            "Грецька",
            "Ґуджараті",
            "Естонська",
            "Євейська",
            "Жемайтська",
            "Ірландська",
            "Ісландська",
            "Іспанська",
            "Італійська",
            "Їдиш",
            "Йорданська",
            "Китайська",
            "Японська",
        ];
        const APOSTROPHE_UNSORTED: &[&str] = &["Вірменська", "В'єтнамська", "Валлійська"];
        const APOSTROPHE_SORTED: &[&str] = &["Валлійська", "В'єтнамська", "Вірменська"];
        const LATIN_UNSORTED: &[&str] = &["Spanish", "english", "German", "Icelandic", "Italian"];
        const LATIN_SORTED: &[&str] = &["english", "German", "Icelandic", "Italian", "Spanish"];

        #[rstest]
        #[case::ukrainian_letters(UKRAINIAN_UNSORTED, UKRAINIAN_SORTED)]
        #[case::apostrophe_ignored(APOSTROPHE_UNSORTED, APOSTROPHE_SORTED)]
        #[case::latin_plain_alphabetical(LATIN_UNSORTED, LATIN_SORTED)]
        fn sorts_language_choices_alphabetically(
            #[case] unsorted: &[&'static str],
            #[case] expected: &[&str],
        ) {
            let listing = listing_of_names(unsorted);

            let languages: Vec<&str> = listing.languages.iter().map(|l| l.name.as_str()).collect();
            assert_eq!(languages, expected);
        }

        #[rstest]
        #[case::ukrainian_letters(UKRAINIAN_UNSORTED, UKRAINIAN_SORTED)]
        #[case::apostrophe_ignored(APOSTROPHE_UNSORTED, APOSTROPHE_SORTED)]
        #[case::latin_plain_alphabetical(LATIN_UNSORTED, LATIN_SORTED)]
        fn sorts_groups_alphabetically(
            #[case] unsorted: &[&'static str],
            #[case] expected: &[&str],
        ) {
            let listing = listing_of_names(unsorted);

            let groups: Vec<&str> = listing.groups.iter().map(|g| g.name.as_str()).collect();
            assert_eq!(groups, expected);
        }

        fn narrowed_to_nothing() -> VoiceListing {
            VoiceListing::derive(
                catalog(),
                ENGINE,
                &filtered("Леся", Some("uk"), GenderFilter::Male),
                name_of,
            )
        }

        #[test]
        fn engine_total_ignores_active_filter() {
            assert_eq!(narrowed_to_nothing().engine_total, 5);
        }

        #[test]
        fn language_choices_ignore_active_filter() {
            let listing = narrowed_to_nothing();

            let choices: Vec<(&str, &str, usize)> = listing
                .languages
                .iter()
                .map(|l| (l.key.as_str(), l.name.as_str(), l.count))
                .collect();
            assert_eq!(
                choices,
                [
                    ("cmn-CN", "cmn-CN", 1),
                    ("en", "English", 3),
                    ("uk", "Ukrainian", 1),
                ]
            );
        }

        #[test]
        fn selected_language_name_survives_filter_matching_nothing() {
            assert_eq!(
                narrowed_to_nothing().selected_language_name(),
                Some("Ukrainian")
            );
        }

        #[test]
        fn shows_no_groups_when_filter_matches_nothing() {
            assert!(narrowed_to_nothing().groups.is_empty());
        }

        #[test]
        fn reads_language_engine_lacks_as_all_languages() {
            let listing = VoiceListing::derive(
                catalog(),
                ENGINE,
                &filtered("", Some("fr"), GenderFilter::All),
                name_of,
            );

            assert_eq!(listing.selected_language, None);
        }

        #[test]
        fn group_counts_follow_filter() {
            let listing = VoiceListing::derive(
                catalog(),
                ENGINE,
                &filtered("", Some("en"), GenderFilter::Female),
                name_of,
            );

            let counts: Vec<usize> = listing.groups.iter().map(VoiceGroup::count).collect();
            assert_eq!(counts, [1]);
        }

        #[test]
        fn lists_nothing_for_unknown_engine() {
            let listing =
                VoiceListing::derive(catalog(), "absent", &VoiceFilter::default(), name_of);

            assert_eq!(
                (
                    listing.engine_total,
                    listing.languages.len(),
                    listing.groups.len()
                ),
                (0, 0, 0)
            );
        }
    }

    mod language_display_name {
        use super::*;

        #[rstest]
        #[case::en_hyphen_region(Language::En, "uk-UA", "Ukrainian")]
        #[case::en_underscore_region(Language::En, "uk_UA", "Ukrainian")]
        #[case::uk_hyphen_region(Language::Uk, "uk-UA", "Українська")]
        #[case::uk_underscore_region(Language::Uk, "uk_UA", "Українська")]
        #[case::en_uncatalogued_code(Language::En, "cmn-CN", "cmn-CN")]
        #[case::uk_uncatalogued_code(Language::Uk, "cmn-CN", "cmn-CN")]
        #[case::en_unknown_language(Language::En, "xx-YY", "xx")]
        #[case::uk_unknown_language(Language::Uk, "xx-YY", "xx")]
        fn reads_catalog_name_or_raw_code(
            #[case] ui: Language,
            #[case] locale: &str,
            #[case] expected: &str,
        ) {
            install_language(ui);

            assert_eq!(
                super::super::language_display_name(&language_key(locale)),
                expected
            );
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn names_unset_language(#[case] ui: Language) {
            install_language(ui);

            assert!(!super::super::language_display_name(&language_key("")).is_empty());
        }
    }

    mod cache {
        use super::*;

        type Request = (&'static str, VoiceFilter, NamesLanguage);

        fn first() -> Request {
            (ENGINE, VoiceFilter::default(), NamesLanguage::En)
        }

        fn derivations_after(requests: Vec<Request>) -> usize {
            let derivations = Cell::new(0);
            let counting = |key: &str| {
                derivations.set(derivations.get() + 1);
                key.to_owned()
            };
            let catalog = Arc::new(vec![voice(ENGINE, "Fred", "en-US", VoiceGender::Male)]);
            let mut cache = VoiceListingCache::default();
            for (engine, filter, names) in requests {
                cache.listing_named(&catalog, engine, &filter, names, counting);
            }
            derivations.get()
        }

        fn narrowed() -> VoiceFilter {
            filtered("f", None, GenderFilter::All)
        }

        #[test]
        fn reuses_listing_when_inputs_are_unchanged() {
            assert_eq!(derivations_after(vec![first(), first()]), 1);
        }

        #[rstest]
        #[case::filter(vec![first(), (ENGINE, narrowed(), NamesLanguage::En)])]
        #[case::engine(vec![
            first(),
            ("piper", VoiceFilter::default(), NamesLanguage::En),
            first(),
        ])]
        #[case::ui_language(vec![first(), (ENGINE, VoiceFilter::default(), NamesLanguage::Uk)])]
        fn derives_again_when_input_changes(#[case] requests: Vec<Request>) {
            assert_eq!(derivations_after(requests), 2);
        }

        #[test]
        fn derives_again_when_catalog_is_replaced() {
            let derivations = Cell::new(0);
            let counting = |key: &str| {
                derivations.set(derivations.get() + 1);
                key.to_owned()
            };
            let catalog = Arc::new(vec![voice(ENGINE, "Fred", "en-US", VoiceGender::Male)]);
            let replaced = Arc::new(catalog.as_ref().clone());
            let filter = VoiceFilter::default();
            let mut cache = VoiceListingCache::default();

            cache.listing_named(&catalog, ENGINE, &filter, NamesLanguage::En, counting);
            cache.listing_named(&replaced, ENGINE, &filter, NamesLanguage::En, counting);

            assert_eq!(derivations.get(), 2);
        }
    }
}
