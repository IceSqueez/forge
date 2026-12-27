#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderEmote {
    pub code: String,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum EmoteSource {
    SevenTvChannel,
    BetterTtvChannel,
    FrankerFaceZChannel,
    SevenTvGlobal,
    BetterTtvGlobal,
    FrankerFaceZGlobal,
}

pub(crate) const PRECEDENCE: [EmoteSource; 6] = [
    EmoteSource::SevenTvChannel,
    EmoteSource::BetterTtvChannel,
    EmoteSource::FrankerFaceZChannel,
    EmoteSource::SevenTvGlobal,
    EmoteSource::BetterTtvGlobal,
    EmoteSource::FrankerFaceZGlobal,
];

const CODE_LENGTH_CAP: usize = 100;
const ID_LENGTH_CAP: usize = 64;
const PROTOCOL_RELATIVE: &str = "//";
const SECURE_SCHEME: &str = "https:";

pub(crate) fn emote(code: &str, url: String) -> Option<ProviderEmote> {
    let code = code.trim();
    let usable =
        !code.is_empty() && code.len() <= CODE_LENGTH_CAP && !code.chars().any(char::is_whitespace);
    usable.then(|| ProviderEmote {
        code: code.to_owned(),
        url,
    })
}

pub(crate) fn is_path_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_LENGTH_CAP
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub(crate) fn absolute_https(raw: &str) -> String {
    match raw.strip_prefix(PROTOCOL_RELATIVE) {
        Some(rest) => format!("{SECURE_SCHEME}{PROTOCOL_RELATIVE}{rest}"),
        None => raw.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod emote_code {
        use super::*;

        #[rstest]
        #[case::padded(" KEKW ".to_owned(), "KEKW".to_owned())]
        #[case::cyrillic("привіт".to_owned(), "привіт".to_owned())]
        #[case::at_length_cap("a".repeat(100), "a".repeat(100))]
        fn is_kept_trimmed(#[case] code: String, #[case] kept: String) {
            assert_eq!(emote(&code, String::new()).map(|e| e.code), Some(kept));
        }

        #[rstest]
        #[case::empty(String::new())]
        #[case::blank("   ".to_owned())]
        #[case::space_inside("two words".to_owned())]
        #[case::tab_inside("tab\tbed".to_owned())]
        #[case::newline_inside("line\nbreak".to_owned())]
        #[case::past_length_cap("a".repeat(101))]
        fn is_refused_when_unusable(#[case] code: String) {
            assert_eq!(emote(&code, String::new()), None);
        }
    }
}
