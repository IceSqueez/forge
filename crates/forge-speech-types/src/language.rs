use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LanguageCode([u8; 2]);

impl LanguageCode {
    pub fn from_locale(locale: &str) -> Option<Self> {
        let primary = locale.split(['-', '_']).next()?.as_bytes();
        let [first, second] = primary else {
            return None;
        };
        if !first.is_ascii_alphabetic() || !second.is_ascii_alphabetic() {
            return None;
        }
        Some(Self([
            first.to_ascii_lowercase(),
            second.to_ascii_lowercase(),
        ]))
    }
}

impl fmt::Display for LanguageCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [first, second] = self.0;
        write!(f, "{}{}", first as char, second as char)
    }
}

impl fmt::Debug for LanguageCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod from_locale {
        use super::*;

        #[rstest]
        #[case::hyphen_region("uk-UA", "uk")]
        #[case::underscore_region("en_US", "en")]
        #[case::lowercase_region("en-gb", "en")]
        #[case::script_and_region("zh-Hans-CN", "zh")]
        #[case::uppercase_bare("EN", "en")]
        #[case::mixed_case_bare("Ru", "ru")]
        #[case::bare("ja", "ja")]
        fn keeps_primary_subtag_lowercased(#[case] locale: &str, #[case] expected: &str) {
            assert_eq!(
                LanguageCode::from_locale(locale).map(|code| code.to_string()),
                Some(expected.to_owned())
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::undetermined("und")]
        #[case::numeric_lcid("0409")]
        #[case::three_letter_with_region("fil-PH")]
        #[case::three_letter("eng")]
        #[case::one_letter("e")]
        #[case::letter_then_digit("e1")]
        #[case::digit_then_letter("1e")]
        #[case::lone_separator("-")]
        #[case::region_only("_US")]
        #[case::leading_space(" en")]
        #[case::trailing_space("en ")]
        fn rejects_locale_without_two_letter_primary_subtag(#[case] locale: &str) {
            assert!(LanguageCode::from_locale(locale).is_none());
        }
    }
}
