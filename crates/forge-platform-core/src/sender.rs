use std::str::FromStr;

use forge_events::SenderRole;
use serde::{Deserialize, Serialize};

use crate::error::PlatformError;

pub const SENDER_FIELD: &str = "sender";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenderPreference {
    #[default]
    Default,
    Streamer,
    #[serde(rename = "bot")]
    BotOnly,
}

impl SenderPreference {
    pub const ALL: [SenderPreference; 3] = [Self::Default, Self::Streamer, Self::BotOnly];

    pub const WIRE_NAMES: &'static [&'static str] = &[
        Self::ALL[0].as_str(),
        Self::ALL[1].as_str(),
        Self::ALL[2].as_str(),
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Streamer => "streamer",
            Self::BotOnly => "bot",
        }
    }

    pub const fn fixed_role(self) -> Option<SenderRole> {
        match self {
            Self::Default => None,
            Self::Streamer => Some(SenderRole::Streamer),
            Self::BotOnly => Some(SenderRole::Bot),
        }
    }
}

impl FromStr for SenderPreference {
    type Err = PlatformError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|sender| sender.as_str() == raw)
            .ok_or_else(|| PlatformError::UnknownSender {
                raw: raw.to_owned(),
            })
    }
}

#[cfg(test)]
mod tests {
    use forge_events::{ActingSender, SENT_AS_FIELD};
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    mod parse {
        use super::*;

        #[rstest]
        #[case::capitalized("Bot")]
        #[case::uppercase("STREAMER")]
        #[case::empty("")]
        #[case::leading_space(" bot")]
        #[case::trailing_space("bot ")]
        #[case::variant_name("bot_only")]
        #[case::unknown_role("broadcaster")]
        fn rejects_non_canonical_wire_name_echoing_it(#[case] raw: &str) {
            assert!(matches!(
                raw.parse::<SenderPreference>(),
                Err(PlatformError::UnknownSender { raw: named }) if named == raw
            ));
        }

        #[rstest]
        fn accepts_own_wire_name(
            #[values(
                SenderPreference::Default,
                SenderPreference::Streamer,
                SenderPreference::BotOnly
            )]
            sender: SenderPreference,
        ) {
            assert_eq!(sender.as_str().parse::<SenderPreference>().unwrap(), sender);
        }

        #[test]
        fn unknown_sender_text_quotes_rejected_value() {
            let reason = "robot".parse::<SenderPreference>().unwrap_err().to_string();

            assert!(reason.contains("\"robot\""), "{reason}");
        }

        #[rstest]
        fn unknown_sender_text_lists_valid_sender(
            #[values("default", "streamer", "bot")] valid: &str,
        ) {
            let reason = "robot".parse::<SenderPreference>().unwrap_err().to_string();

            assert!(reason.contains(valid), "{reason}");
        }
    }

    mod serialize {
        use super::*;

        #[rstest]
        fn uses_wire_name(
            #[values(
                SenderPreference::Default,
                SenderPreference::Streamer,
                SenderPreference::BotOnly
            )]
            sender: SenderPreference,
        ) {
            assert_eq!(
                serde_json::to_value(sender).unwrap(),
                json!(sender.as_str())
            );
        }
    }

    #[test]
    fn acting_sender_is_recorded_under_sent_as_with_its_role_and_login() {
        for (role, wire) in [(SenderRole::Bot, "bot"), (SenderRole::Streamer, "streamer")] {
            let mut payload = json!({ "channel": "twitch", "message": "hi" });

            ActingSender {
                role,
                login: "forgebot".to_owned(),
            }
            .insert_into(&mut payload);

            assert_eq!(
                payload,
                json!({
                    "channel": "twitch",
                    "message": "hi",
                    SENT_AS_FIELD: { "role": wire, "login": "forgebot" },
                })
            );
        }
    }

    #[test]
    fn acting_sender_leaves_a_non_object_payload_untouched() {
        let mut payload = json!("plain");

        ActingSender {
            role: SenderRole::Bot,
            login: "forgebot".to_owned(),
        }
        .insert_into(&mut payload);

        assert_eq!(payload, json!("plain"));
    }
}
