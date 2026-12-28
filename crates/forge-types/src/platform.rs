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

        #[rstest]
        fn serde_uses_canonical_id(
            #[values(PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick)]
            platform: PlatformId,
        ) {
            let json = serde_json::to_string(&platform).unwrap();
            assert_eq!(
                (
                    json.clone(),
                    serde_json::from_str::<PlatformId>(&json).unwrap()
                ),
                (format!("\"{}\"", platform.as_str()), platform)
            );
        }

        #[rstest]
        #[case::capitalized("Twitch", PlatformId::Twitch)]
        #[case::padded_uppercase(" KICK\t", PlatformId::Kick)]
        #[case::camel_case("YouTube", PlatformId::YouTube)]
        #[case::canonical("youtube", PlatformId::YouTube)]
        fn from_wire_accepts_padded_id_in_any_case(
            #[case] raw: &str,
            #[case] expected: PlatformId,
        ) {
            assert_eq!(PlatformId::from_wire(raw), Some(expected));
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::truncated("twitc")]
        #[case::suffixed("twitch2")]
        #[case::inner_space("tw itch")]
        fn from_wire_rejects_unknown_id(#[case] raw: &str) {
            assert_eq!(PlatformId::from_wire(raw), None);
        }

        #[rstest]
        #[case::twitch("twitch", PlatformId::Twitch)]
        #[case::youtube("youtube", PlatformId::YouTube)]
        #[case::kick("kick", PlatformId::Kick)]
        fn from_canonical_accepts_exact_id(#[case] raw: &str, #[case] expected: PlatformId) {
            assert_eq!(PlatformId::from_canonical(raw), Some(expected));
        }

        #[rstest]
        #[case::capitalized("Twitch")]
        #[case::uppercase("KICK")]
        #[case::leading_space(" twitch")]
        #[case::trailing_newline("kick\n")]
        #[case::underscored("you_tube")]
        #[case::empty("")]
        #[case::removed_platform("trovo")]
        fn from_canonical_rejects_inexact_id(#[case] raw: &str) {
            assert_eq!(PlatformId::from_canonical(raw), None);
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch, true)]
        #[case::youtube(PlatformId::YouTube, false)]
        #[case::kick(PlatformId::Kick, false)]
        fn supports_whispers_on_twitch_only(#[case] platform: PlatformId, #[case] expected: bool) {
            assert_eq!(platform.supports_whispers(), expected);
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch, true)]
        #[case::youtube(PlatformId::YouTube, false)]
        #[case::kick(PlatformId::Kick, true)]
        fn issues_unique_logins_everywhere_but_youtube(
            #[case] platform: PlatformId,
            #[case] expected: bool,
        ) {
            assert_eq!(platform.issues_unique_logins(), expected);
        }
    }

    mod resolve_chat_target {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::blank(" \t")]
        fn reads_blank_as_broadcast(#[case] raw: &str) {
            assert_eq!(resolve_chat_target(raw), Ok(None));
        }

        #[rstest]
        #[case::capitalized("Twitch", PlatformId::Twitch)]
        #[case::padded_uppercase("  YOUTUBE ", PlatformId::YouTube)]
        #[case::canonical("kick", PlatformId::Kick)]
        fn normalizes_known_platform(#[case] raw: &str, #[case] expected: PlatformId) {
            assert_eq!(resolve_chat_target(raw), Ok(Some(expected)));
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

        #[rstest]
        fn rejection_lists_every_valid_target(#[values("twitch", "youtube", "kick")] valid: &str) {
            let reason = resolve_chat_target(" myspace ").unwrap_err();
            let Some(crate::MessageArg::Verbatim(listed)) = reason.arg("valid") else {
                panic!("expected a verbatim list of valid targets: {reason:?}");
            };
            assert!(listed.as_str().contains(valid), "{}", listed.as_str());
        }
    }

    mod requested_chat_target {
        use super::*;

        #[rstest]
        #[case::bare("twitch", "twitch")]
        #[case::spaces_and_tab("  kick \t", "kick")]
        #[case::line_breaks("\r\nyoutube\n", "youtube")]
        #[case::inner_space_kept("my chat", "my chat")]
        fn trims_padding(#[case] raw: &str, #[case] expected: &str) {
            assert_eq!(requested_chat_target(raw), Some(expected));
        }

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::control_whitespace("\t\r\n")]
        #[case::unicode_whitespace("\u{3000}\u{a0}")]
        fn reads_blank_as_broadcast(#[case] raw: &str) {
            assert_eq!(requested_chat_target(raw), None);
        }
    }
}
