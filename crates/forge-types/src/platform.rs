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
    use super::*;

    #[test]
    fn platform_id_wire_strings_match_protocol_contract() {
        for (variant, expected_wire) in [
            (PlatformId::Twitch, "twitch"),
            (PlatformId::YouTube, "youtube"),
            (PlatformId::Kick, "kick"),
        ] {
            let json = serde_json::to_string(&variant).unwrap();
            assert_eq!(
                json,
                format!("\"{expected_wire}\""),
                "{variant:?} serializes to wrong wire string"
            );
            let back: PlatformId = serde_json::from_str(&json).unwrap();
            assert_eq!(
                back, variant,
                "deserializing {json} did not yield {variant:?}"
            );
        }
    }

    #[test]
    fn from_wire_accepts_any_case_and_padding_and_rejects_everything_else() {
        for (raw, expected) in [
            ("Twitch", Some(PlatformId::Twitch)),
            (" KICK\t", Some(PlatformId::Kick)),
            ("YouTube", Some(PlatformId::YouTube)),
            ("youtube", Some(PlatformId::YouTube)),
            ("", None),
            ("   ", None),
            ("twitc", None),
            ("twitch2", None),
            ("tw itch", None),
        ] {
            assert_eq!(PlatformId::from_wire(raw), expected, "raw {raw:?}");
        }
    }

    #[test]
    fn parse_accepts_only_exact_canonical_ids() {
        for (raw, expected) in [
            ("twitch", Some(PlatformId::Twitch)),
            ("youtube", Some(PlatformId::YouTube)),
            ("kick", Some(PlatformId::Kick)),
            ("Twitch", None),
            ("KICK", None),
            (" twitch", None),
            ("kick\n", None),
            ("you_tube", None),
            ("", None),
            ("trovo", None),
        ] {
            assert_eq!(PlatformId::from_canonical(raw), expected, "raw {raw:?}");
        }
    }

    #[test]
    fn resolve_chat_target_reads_blank_as_broadcast_and_normalizes_known_platforms() {
        for (raw, expected) in [
            ("", None),
            (" \t", None),
            ("Twitch", Some(PlatformId::Twitch)),
            ("  YOUTUBE ", Some(PlatformId::YouTube)),
            ("kick", Some(PlatformId::Kick)),
        ] {
            assert_eq!(resolve_chat_target(raw), Ok(expected), "raw {raw:?}");
        }
    }

    #[test]
    fn resolve_chat_target_rejects_unknown_names_listing_every_valid_target() {
        let reason = resolve_chat_target(" myspace ").unwrap_err();

        assert_eq!(
            (reason.code(), reason.arg("target")),
            (
                &UNKNOWN_CHAT_TARGET,
                Some(&crate::MessageArg::Verbatim(VerbatimText::new("myspace")))
            )
        );
        let Some(crate::MessageArg::Verbatim(listed)) = reason.arg("valid") else {
            panic!("expected a verbatim list of valid targets: {reason:?}");
        };
        for valid in ["twitch", "youtube", "kick"] {
            assert!(listed.as_str().contains(valid), "{}", listed.as_str());
        }
    }

    #[test]
    fn requested_chat_target_trims_padding_and_reads_blank_as_broadcast() {
        for (raw, expected) in [
            ("twitch", Some("twitch")),
            ("  kick \t", Some("kick")),
            ("\r\nyoutube\n", Some("youtube")),
            ("my chat", Some("my chat")),
            ("", None),
            ("   ", None),
            ("\t\r\n", None),
            ("\u{3000}\u{a0}", None),
        ] {
            assert_eq!(requested_chat_target(raw), expected, "raw {raw:?}");
        }
    }
}
