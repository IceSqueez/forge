use forge_types::PlatformId;

const PLATFORM_SEPARATOR: char = ':';

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasKey {
    pub platform: Option<PlatformId>,
    pub handle: String,
}

impl AliasKey {
    pub fn new(platform: Option<PlatformId>, handle: &str) -> Self {
        Self {
            platform,
            handle: handle.to_owned(),
        }
    }

    pub fn parse(stored: &str) -> Self {
        let (platform, handle) = split_stored(stored);
        Self::new(platform, handle)
    }

    pub fn to_stored(&self) -> String {
        match self.platform {
            Some(platform) => format!("{}{PLATFORM_SEPARATOR}{}", platform.as_str(), self.handle),
            None => self.handle.clone(),
        }
    }
}

pub(crate) fn split_stored(stored: &str) -> (Option<PlatformId>, &str) {
    stored
        .split_once(PLATFORM_SEPARATOR)
        .and_then(|(token, handle)| {
            PlatformId::from_canonical(token).map(|platform| (Some(platform), handle))
        })
        .unwrap_or((None, stored))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod parse {
        use super::*;

        #[rstest]
        #[case::twitch_scope("twitch:77", Some(PlatformId::Twitch), "77")]
        #[case::youtube_scope("youtube:Alice", Some(PlatformId::YouTube), "Alice")]
        #[case::separator_inside_handle("kick:a:b", Some(PlatformId::Kick), "a:b")]
        #[case::empty_handle("twitch:", Some(PlatformId::Twitch), "")]
        #[case::bare_name("Alice", None, "Alice")]
        #[case::unknown_platform_token("discord:Alice", None, "discord:Alice")]
        #[case::capitalized_platform_token("Twitch:Alice", None, "Twitch:Alice")]
        #[case::colon_in_display_name("Mr: X", None, "Mr: X")]
        #[case::empty_platform_token(":Alice", None, ":Alice")]
        #[case::empty_key("", None, "")]
        fn scopes_key_only_for_exact_platform_token(
            #[case] stored: &str,
            #[case] platform: Option<PlatformId>,
            #[case] handle: &str,
        ) {
            assert_eq!(AliasKey::parse(stored), AliasKey::new(platform, handle));
        }
    }

    mod to_stored {
        use super::*;

        #[rstest]
        #[case::scoped("twitch:77")]
        #[case::bare("Alice")]
        #[case::unknown_platform_token("discord:Alice")]
        #[case::colon_in_display_name("Mr: X")]
        #[case::capitalized_platform_token("Twitch:Alice")]
        #[case::empty_handle("twitch:")]
        #[case::separator_inside_handle("kick:a:b")]
        #[case::cyrillic_handle("youtube:Зірка")]
        #[case::lone_separator(":")]
        #[case::empty_key("")]
        fn restores_parsed_key_byte_for_byte(#[case] stored: &str) {
            assert_eq!(AliasKey::parse(stored).to_stored(), stored);
        }

        #[rstest]
        #[case::latin("Alice")]
        #[case::cyrillic("Зірка")]
        #[case::underscore_digits("user_42")]
        #[case::empty("")]
        fn parses_back_to_built_key_for_every_platform_scope(#[case] handle: &str) {
            for platform in PlatformId::ALL.into_iter().map(Some).chain([None]) {
                let key = AliasKey::new(platform, handle);
                assert_eq!(AliasKey::parse(&key.to_stored()), key, "{key:?}");
            }
        }
    }
}
