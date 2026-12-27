use crate::alphabet_order::alphabet_key;
use crate::option_choices::ChoiceOption;
use forge_components::{PickerItem, tr};
use forge_speech_types::EngineVoiceRef;
use forge_speech_types::TtsVoice;
use forge_tts_core::engine_display_name;
use gpui::SharedString;

const UNLISTED_STORED_VOICE: &str = "stored";

pub struct AliasVoiceChoices {
    pub items: Vec<PickerItem>,
    pub current: Option<SharedString>,
}

fn display_locale(voice: &TtsVoice) -> String {
    voice.locale.replace('_', "-")
}

pub fn voice_row_sublabel(voice: &TtsVoice) -> String {
    let engine = engine_display_name(&voice.engine_id.0);
    if voice.locale.is_empty() {
        engine.to_owned()
    } else {
        format!("{engine} - {}", display_locale(voice))
    }
}

fn installed_voice_position(
    voices: &[TtsVoice],
    engine: Option<&str>,
    voice_id: &str,
) -> Option<usize> {
    voices.iter().position(|voice| {
        voice.id.0 == voice_id && engine.is_none_or(|engine| voice.engine_id.0 == engine)
    })
}

pub fn alias_voice_choices(
    voices: &[TtsVoice],
    engine: Option<&str>,
    stored_voice: &str,
) -> AliasVoiceChoices {
    let mut offered: Vec<(usize, &TtsVoice)> = voices
        .iter()
        .enumerate()
        .filter(|(_, voice)| engine.is_none_or(|engine| voice.engine_id.0 == engine))
        .collect();
    offered
        .sort_by_cached_key(|(_, voice)| (alphabet_key(&voice.name), alphabet_key(&voice.locale)));
    let installed = offered.iter().map(|(index, voice)| PickerItem {
        id: index.to_string().into(),
        label: voice.name.clone().into(),
        sublabel: Some(voice_row_sublabel(voice).into()),
        icon: None,
    });

    let position = installed_voice_position(voices, engine, stored_voice);
    let unlisted = (position.is_none() && !stored_voice.is_empty()).then(|| PickerItem {
        id: UNLISTED_STORED_VOICE.into(),
        label: stored_voice.to_owned().into(),
        sublabel: Some(tr!("tts_aliases_form_voice_not_installed").into()),
        icon: None,
    });
    let current = position
        .map(|position| SharedString::from(position.to_string()))
        .or_else(|| unlisted.as_ref().map(|item| item.id.clone()));
    AliasVoiceChoices {
        items: unlisted.into_iter().chain(installed).collect(),
        current,
    }
}

pub fn alias_voice_field(
    voices: &[TtsVoice],
    engine: Option<&str>,
    stored_voice: &str,
) -> Option<String> {
    if stored_voice.is_empty() {
        return None;
    }
    let installed = installed_voice_position(voices, engine, stored_voice)
        .and_then(|position| voices.get(position));
    Some(match installed {
        Some(voice) if voice.locale.is_empty() => voice.name.clone(),
        Some(voice) => format!("{} ({})", voice.name, display_locale(voice)),
        None => format!(
            "{stored_voice} - {}",
            tr!("tts_aliases_form_voice_not_installed")
        ),
    })
}

pub fn engine_voice_options(voices: &[TtsVoice]) -> Vec<ChoiceOption> {
    let mut options: Vec<ChoiceOption> = voices
        .iter()
        .map(|voice| {
            let encoded = EngineVoiceRef::new(voice.engine_id.0.clone(), voice.id.0.clone());
            let engine = engine_display_name(&voice.engine_id.0);
            let label = if voice.locale.is_empty() {
                format!("{engine} - {}", voice.name)
            } else {
                format!("{engine} - {} ({})", voice.name, voice.locale)
            };
            ChoiceOption::new(encoded.to_string(), label)
        })
        .collect();
    options.sort_by(|a, b| a.label.cmp(&b.label));
    options
}

#[cfg(test)]
mod tests {
    use forge_components::item_matches;
    use forge_speech_types::{EngineId, VoiceGender, VoiceId};
    use forge_storage::Language;
    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;

    fn voice(engine_id: &str, id: &str, name: &str, locale: &str) -> TtsVoice {
        TtsVoice {
            id: VoiceId(id.to_owned()),
            name: name.to_owned(),
            locale: locale.to_owned(),
            gender: VoiceGender::Neutral,
            engine_id: EngineId(engine_id.to_owned()),
            is_neural: false,
            sample_rate_hint: 22_050,
        }
    }

    fn catalog() -> Vec<TtsVoice> {
        vec![
            voice("piper", "en_US/amy", "amy", "en_US"),
            voice("piper", "uk_UA/lada", "Lada", "uk_UA"),
            voice("piper", "de_DE/eva", "Eva", "de-DE"),
            voice("sapi", "zira", "Zira", ""),
        ]
    }

    fn rows(choices: &AliasVoiceChoices) -> Vec<(String, Option<String>)> {
        choices
            .items
            .iter()
            .map(|item| {
                (
                    item.label.to_string(),
                    item.sublabel.as_ref().map(ToString::to_string),
                )
            })
            .collect()
    }

    fn row(label: &str, sublabel: &str) -> (String, Option<String>) {
        (label.to_owned(), Some(sublabel.to_owned()))
    }

    mod engine_voice_options {
        use super::*;

        #[test]
        fn encode_engine_voice_sorted_by_label() {
            let voices = [
                voice("piper", "en_US/amy", "amy", "en_US"),
                voice("sapi", "zira", "Zira", ""),
                voice("nsspeech", "uk.lesya", "Lesya", "uk-UA"),
            ];

            let options = engine_voice_options(&voices);

            assert_eq!(
                options,
                vec![
                    ChoiceOption::new("nsspeech/uk.lesya", "Apple AVSpeech - Lesya (uk-UA)"),
                    ChoiceOption::new("sapi/zira", "Microsoft SAPI 5 - Zira"),
                    ChoiceOption::new("piper/en_US/amy", "Piper - amy (en_US)"),
                ]
            );
        }
    }

    mod alias_voice_choices {
        use super::*;

        #[test]
        fn lists_chosen_engine_alphabetically_with_locale_in_row() {
            let choices = alias_voice_choices(&catalog(), Some("piper"), "uk_UA/lada");

            assert_eq!(
                rows(&choices),
                [
                    row("amy", "Piper - en-US"),
                    row("Eva", "Piper - de-DE"),
                    row("Lada", "Piper - uk-UA"),
                ]
            );
        }

        #[test]
        fn marks_stored_voice_as_current() {
            let choices = alias_voice_choices(&catalog(), Some("piper"), "uk_UA/lada");

            assert_eq!(choices.current.as_deref(), Some("1"));
        }

        #[test]
        fn offers_every_voice_with_engine_when_engine_unset() {
            let choices = alias_voice_choices(&catalog(), None, "");

            assert_eq!(choices.items.len(), 4);
            assert_eq!(
                rows(&choices).last(),
                Some(&row("Zira", "Microsoft SAPI 5"))
            );
        }

        #[test]
        fn marks_nothing_current_when_nothing_stored() {
            let choices = alias_voice_choices(&catalog(), None, "");

            assert_eq!(choices.current, None);
        }

        #[rstest]
        #[case::uninstalled(Some("piper"), "uk_UA/gone")]
        #[case::installed_on_other_engine(Some("sapi"), "en_US/amy")]
        fn keeps_missing_stored_voice_on_top_as_current(
            #[case] engine: Option<&str>,
            #[case] stored: &str,
        ) {
            install_language(Language::En);

            let choices = alias_voice_choices(&catalog(), engine, stored);

            assert_eq!(rows(&choices).first(), Some(&row(stored, "Not installed")));
            assert_eq!(choices.current.as_deref(), Some(UNLISTED_STORED_VOICE));
        }

        #[rstest]
        #[case::name("lad", vec!["Lada"])]
        #[case::locale("uk-UA", vec!["Lada"])]
        #[case::locale_prefix("de", vec!["Eva"])]
        #[case::no_match("fr-FR", vec![])]
        fn search_finds_voice_by_name_or_locale(#[case] query: &str, #[case] expected: Vec<&str>) {
            let choices = alias_voice_choices(&catalog(), Some("piper"), "");

            let found: Vec<&str> = choices
                .items
                .iter()
                .filter(|item| item_matches(&item.label, item.sublabel.as_deref(), query))
                .map(|item| item.label.as_ref())
                .collect();

            assert_eq!(found, expected);
        }
    }

    mod alias_voice_field {
        use super::*;

        #[rstest]
        #[case::installed_with_locale("uk_UA/lada", Some("Lada (uk-UA)"))]
        #[case::installed_without_locale("zira", Some("Zira"))]
        #[case::nothing_stored("", None)]
        fn names_installed_voice(#[case] stored: &str, #[case] expected: Option<&str>) {
            assert_eq!(
                alias_voice_field(&catalog(), None, stored).as_deref(),
                expected
            );
        }

        #[rstest]
        #[case::uninstalled(Some("piper"), "uk_UA/gone")]
        #[case::installed_on_other_engine(Some("sapi"), "en_US/amy")]
        fn marks_missing_stored_voice_not_installed(
            #[case] engine: Option<&str>,
            #[case] stored: &str,
        ) {
            install_language(Language::En);

            assert_eq!(
                alias_voice_field(&catalog(), engine, stored),
                Some(format!("{stored} - Not installed"))
            );
        }
    }
}
