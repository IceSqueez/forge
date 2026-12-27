use forge_speech_types::{LanguageCode, TtsVoice};

pub(crate) fn voice_speaks_language(voice: &TtsVoice, language: LanguageCode) -> bool {
    LanguageCode::from_locale(&voice.locale) == Some(language)
}

pub(crate) fn candidate_languages(catalog: &[TtsVoice]) -> Vec<LanguageCode> {
    let mut languages = Vec::new();
    for voice in catalog {
        if let Some(code) = LanguageCode::from_locale(&voice.locale)
            && !languages.contains(&code)
        {
            languages.push(code);
        }
    }
    languages
}

#[cfg(test)]
mod tests {
    use forge_speech_types::{EngineId, VoiceGender, VoiceId};
    use rstest::rstest;

    use super::*;

    fn make_voice(id: &str, locale: &str) -> TtsVoice {
        TtsVoice {
            id: VoiceId(id.into()),
            name: id.into(),
            locale: locale.into(),
            gender: VoiceGender::Neutral,
            engine_id: EngineId("piper".into()),
            is_neural: false,
            sample_rate_hint: 22_050,
        }
    }

    fn language(code: &str) -> LanguageCode {
        LanguageCode::from_locale(code).unwrap()
    }

    #[rstest]
    #[case::same_language_with_region("uk-UA", true)]
    #[case::bare_language("uk", true)]
    #[case::other_language("en-US", false)]
    #[case::unreadable_locale("und", false)]
    fn voice_speaks_language_matches_primary_subtag(#[case] locale: &str, #[case] expected: bool) {
        assert_eq!(
            voice_speaks_language(&make_voice("v", locale), language("uk")),
            expected
        );
    }

    #[test]
    fn candidate_languages_lists_each_readable_language_once_in_catalog_order() {
        let catalog = vec![
            make_voice("a", "en-US"),
            make_voice("b", "uk-UA"),
            make_voice("c", "en-GB"),
            make_voice("d", ""),
            make_voice("e", "und"),
            make_voice("f", "ru_RU"),
        ];
        let codes: Vec<String> = candidate_languages(&catalog)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(codes, vec!["en", "uk", "ru"]);
    }
}
