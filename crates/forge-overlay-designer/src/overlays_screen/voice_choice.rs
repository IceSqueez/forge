use forge_components::tr;
use forge_form_kit::ChoiceOption;

const DEFAULT_VOICE: &str = "";

pub(super) fn speech_voice_choices(voices: &[ChoiceOption], selected: &str) -> Vec<ChoiceOption> {
    let mut options = vec![ChoiceOption::new(
        DEFAULT_VOICE,
        tr!("overlays_voice_default"),
    )];
    options.extend(voices.iter().cloned());
    let listed = selected == DEFAULT_VOICE || voices.iter().any(|option| option.value == selected);
    if !listed {
        options.push(ChoiceOption::new(
            selected,
            tr!("overlays_voice_not_installed", voice = selected),
        ));
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> Vec<ChoiceOption> {
        vec![
            ChoiceOption::new("piper/amy", "Piper - amy (en_US)"),
            ChoiceOption::new("sapi/zira", "Microsoft SAPI 5 - Zira"),
        ]
    }

    fn values(options: &[ChoiceOption]) -> Vec<&str> {
        options.iter().map(|option| option.value.as_str()).collect()
    }

    mod speech_voice_choices {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::no_selection(installed(), "", vec!["", "piper/amy", "sapi/zira"])]
        #[case::installed_selection(installed(), "sapi/zira", vec!["", "piper/amy", "sapi/zira"])]
        #[case::no_voices(Vec::new(), "", vec![""])]
        fn lists_default_then_installed(
            #[case] voices: Vec<ChoiceOption>,
            #[case] selected: &str,
            #[case] expected: Vec<&str>,
        ) {
            let options = speech_voice_choices(&voices, selected);

            assert_eq!(values(&options), expected);
        }

        #[test]
        fn labels_leading_choice_as_default_voice() {
            crate::test_support::install_language(forge_storage::Language::En);

            let options = speech_voice_choices(&installed(), "");

            assert_eq!(options[0].label, "Default voice");
        }

        #[rstest]
        #[case::missing_from_installed(installed(), "piper/ghost")]
        #[case::no_voices(Vec::new(), "piper/amy")]
        fn marks_uninstalled_stored_voice_last(
            #[case] voices: Vec<ChoiceOption>,
            #[case] selected: &str,
        ) {
            crate::test_support::install_language(forge_storage::Language::En);

            let options = speech_voice_choices(&voices, selected);

            let last = options.last().expect("the list is never empty");
            assert_eq!(
                (
                    options.len(),
                    last.value.as_str(),
                    last.label.replace(crate::test_support::FORMAT_ISOLATES, "")
                ),
                (
                    voices.len() + 2,
                    selected,
                    format!("{selected} - not installed")
                ),
            );
        }
    }
}
