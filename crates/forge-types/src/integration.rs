use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::platform::PlatformId;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IntegrationId(Cow<'static, str>);

impl IntegrationId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(Cow::Owned(id.into()))
    }

    pub const fn from_static(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub trait IntegrationAvailability: Send + Sync {
    fn is_disabled(&self, integration: &IntegrationId) -> bool;

    fn any_chat_platform_enabled(&self) -> bool {
        PlatformId::ALL
            .iter()
            .any(|platform| !self.is_disabled(&IntegrationId::from_static(platform.as_str())))
    }

    fn any_whisper_platform_enabled(&self) -> bool {
        PlatformId::ALL
            .iter()
            .filter(|platform| platform.supports_whispers())
            .any(|platform| !self.is_disabled(&IntegrationId::from_static(platform.as_str())))
    }
}

impl fmt::Display for IntegrationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rstest::rstest;

    use super::*;

    struct Disabled(HashSet<&'static str>);

    impl IntegrationAvailability for Disabled {
        fn is_disabled(&self, integration: &IntegrationId) -> bool {
            self.0.contains(integration.as_str())
        }
    }

    mod any_chat_platform_enabled {
        use super::*;

        #[rstest]
        #[case::nothing_disabled(&[], true)]
        #[case::only_non_chat_disabled(&["obs"], true)]
        #[case::twitch_left(&["youtube", "kick"], true)]
        #[case::youtube_left(&["twitch", "kick"], true)]
        #[case::kick_left(&["twitch", "youtube"], true)]
        #[case::kick_left_beside_disabled_non_chat(&["twitch", "youtube", "obs", "vtube"], true)]
        #[case::every_chat_platform(&["twitch", "youtube", "kick"], false)]
        #[case::every_chat_platform_and_non_chat(&["twitch", "youtube", "kick", "obs"], false)]
        fn returns_false_only_when_every_chat_platform_is_disabled(
            #[case] disabled: &[&'static str],
            #[case] expected: bool,
        ) {
            let availability = Disabled(disabled.iter().copied().collect());
            assert_eq!(availability.any_chat_platform_enabled(), expected);
        }
    }

    mod any_whisper_platform_enabled {
        use super::*;

        #[rstest]
        #[case::nothing_disabled(&[], true)]
        #[case::only_twitch_left(&["youtube", "kick"], true)]
        #[case::twitch_disabled(&["twitch"], false)]
        fn follows_whisper_capable_platform_only(
            #[case] disabled: &[&'static str],
            #[case] expected: bool,
        ) {
            let availability = Disabled(disabled.iter().copied().collect());
            assert_eq!(availability.any_whisper_platform_enabled(), expected);
        }
    }
}
