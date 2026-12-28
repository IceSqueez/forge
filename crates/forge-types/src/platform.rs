use serde::{Deserialize, Serialize};

use crate::integration::IntegrationId;
use crate::message::{MessageRef, UNKNOWN_CHAT_TARGET, VerbatimText};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformId {
    Twitch,
    #[serde(rename = "youtube")]
    YouTube,
    Kick,
}

impl PlatformId {
    pub const ALL: [PlatformId; 3] = [PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick];

    pub const fn as_str(self) -> &'static str {
        match self {
            PlatformId::Twitch => "twitch",
            PlatformId::YouTube => "youtube",
            PlatformId::Kick => "kick",
        }
    }

    pub fn from_canonical(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|platform| platform.as_str() == raw)
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        Self::ALL
            .into_iter()
            .find(|platform| platform.as_str().eq_ignore_ascii_case(raw))
    }

    pub const fn integration_id(self) -> IntegrationId {
        IntegrationId::from_static(self.as_str())
    }

    pub const fn supports_whispers(self) -> bool {
        matches!(self, PlatformId::Twitch)
    }

    pub const fn issues_unique_logins(self) -> bool {
        !matches!(self, PlatformId::YouTube)
    }
}

pub fn requested_chat_target(raw: &str) -> Option<&str> {
    let target = raw.trim();
    (!target.is_empty()).then_some(target)
}

pub fn resolve_chat_target(raw: &str) -> Result<Option<PlatformId>, MessageRef> {
    let Some(target) = requested_chat_target(raw) else {
        return Ok(None);
    };
    PlatformId::from_wire(target)
        .map(Some)
        .ok_or_else(|| unknown_chat_target_message(target))
}

pub fn unknown_chat_target_message(target: &str) -> MessageRef {
    let valid = PlatformId::ALL.map(PlatformId::as_str).join(", ");
    MessageRef::new(UNKNOWN_CHAT_TARGET)
        .with_arg("target", VerbatimText::new(target))
        .with_arg("valid", VerbatimText::new(valid))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod platform_id {
        use super::*;

        #[test]
        fn serde_uses_canonical_id() {
            for platform in PlatformId::ALL {
                let json = serde_json::to_string(&platform).unwrap();
                assert_eq!(
                    (
                        json.clone(),
                        serde_json::from_str::<PlatformId>(&json).unwrap()
                    ),
                    (format!("\"{}\"", platform.as_str()), platform)
                );
            }
        }

        #[test]
        fn from_wire_accepts_padded_id_in_any_case() {
            assert_eq!(PlatformId::from_wire(" KICK\t"), Some(PlatformId::Kick));
        }

        #[rstest]
        #[case::truncated("twitc")]
        #[case::suffixed("twitch2")]
        fn from_wire_rejects_unknown_id(#[case] raw: &str) {
            assert_eq!(PlatformId::from_wire(raw), None);
        }

        #[test]
        fn from_canonical_accepts_exact_id() {
            for platform in PlatformId::ALL {
                assert_eq!(
                    PlatformId::from_canonical(platform.as_str()),
                    Some(platform)
                );
            }
        }

        #[rstest]
        #[case::capitalized("Twitch")]
        #[case::leading_space(" twitch")]
        fn from_canonical_rejects_inexact_id(#[case] raw: &str) {
            assert_eq!(PlatformId::from_canonical(raw), None);
        }

        #[test]
        fn supports_whispers_on_twitch_only() {
            let whispering: Vec<_> = PlatformId::ALL
                .into_iter()
                .filter(|platform| platform.supports_whispers())
                .collect();
            assert_eq!(whispering, [PlatformId::Twitch]);
        }

        #[test]
        fn issues_unique_logins_everywhere_but_youtube() {
            let unique: Vec<_> = PlatformId::ALL
                .into_iter()
                .filter(|platform| platform.issues_unique_logins())
                .collect();
            assert_eq!(unique, [PlatformId::Twitch, PlatformId::Kick]);
        }
    }

    mod resolve_chat_target {
        use super::*;

        #[test]
        fn reads_blank_as_broadcast() {
            assert_eq!(resolve_chat_target(" \t"), Ok(None));
        }

        #[test]
        fn normalizes_known_platform() {
            assert_eq!(
                resolve_chat_target("  YOUTUBE "),
                Ok(Some(PlatformId::YouTube))
            );
        }

        #[test]
        fn rejects_unknown_name_echoing_trimmed_target() {
            let reason = resolve_chat_target(" myspace ").unwrap_err();
            assert_eq!(
                (reason.code(), reason.arg("target")),
                (
                    &UNKNOWN_CHAT_TARGET,
                    Some(&crate::MessageArg::Verbatim(VerbatimText::new("myspace")))
                )
            );
        }

        #[test]
        fn rejection_lists_every_valid_target() {
            let reason = resolve_chat_target(" myspace ").unwrap_err();
            let Some(crate::MessageArg::Verbatim(listed)) = reason.arg("valid") else {
                panic!("expected a verbatim list of valid targets: {reason:?}");
            };
            let missing: Vec<_> = PlatformId::ALL
                .map(PlatformId::as_str)
                .into_iter()
                .filter(|valid| !listed.as_str().contains(valid))
                .collect();
            assert!(missing.is_empty(), "{}", listed.as_str());
        }
    }

    mod requested_chat_target {
        use super::*;

        #[rstest]
        #[case::spaces_and_tab("  kick \t", "kick")]
        #[case::inner_space_kept("my chat", "my chat")]
        fn trims_padding(#[case] raw: &str, #[case] expected: &str) {
            assert_eq!(requested_chat_target(raw), Some(expected));
        }

        #[rstest]
        #[case::empty("")]
        #[case::unicode_whitespace("\u{3000}\u{a0}")]
        fn reads_blank_as_broadcast(#[case] raw: &str) {
            assert_eq!(requested_chat_target(raw), None);
        }
    }
}
