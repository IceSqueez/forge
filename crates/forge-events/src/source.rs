use std::str::FromStr;

use forge_types::{DataOrigin, PlatformId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown event source {0:?}")]
pub struct UnknownEventSource(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSource {
    Twitch,
    #[serde(rename = "youtube")]
    YouTube,
    Kick,
    Core,
    Rhai,
    Http,
    Obs,
    #[serde(rename = "vtube")]
    VTube,
    Discord,
    Midi,
    Hotkey,
    Timer,
    Server,
    Audio,
    Donation,
}

impl EventSource {
    pub const ALL: [Self; 15] = [
        Self::Twitch,
        Self::YouTube,
        Self::Kick,
        Self::Core,
        Self::Rhai,
        Self::Http,
        Self::Obs,
        Self::VTube,
        Self::Discord,
        Self::Midi,
        Self::Hotkey,
        Self::Timer,
        Self::Server,
        Self::Audio,
        Self::Donation,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Twitch => "twitch",
            Self::YouTube => "youtube",
            Self::Kick => "kick",
            Self::Core => "core",
            Self::Rhai => "rhai",
            Self::Http => "http",
            Self::Obs => "obs",
            Self::VTube => "vtube",
            Self::Discord => "discord",
            Self::Midi => "midi",
            Self::Hotkey => "hotkey",
            Self::Timer => "timer",
            Self::Server => "server",
            Self::Audio => "audio",
            Self::Donation => "donation",
        }
    }

    pub fn to_platform_id(self) -> Option<PlatformId> {
        match self {
            Self::Twitch => Some(PlatformId::Twitch),
            Self::YouTube => Some(PlatformId::YouTube),
            Self::Kick => Some(PlatformId::Kick),
            Self::Core
            | Self::Rhai
            | Self::Http
            | Self::Obs
            | Self::VTube
            | Self::Discord
            | Self::Midi
            | Self::Hotkey
            | Self::Timer
            | Self::Server
            | Self::Audio
            | Self::Donation => None,
        }
    }

    pub fn platform_origin_or(self, otherwise: DataOrigin) -> DataOrigin {
        self.to_platform_id()
            .map_or(otherwise, DataOrigin::Platform)
    }
}

impl FromStr for EventSource {
    type Err = UnknownEventSource;

    fn from_str(wire_name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|source| source.as_str() == wire_name)
            .ok_or_else(|| UnknownEventSource(wire_name.to_owned()))
    }
}

impl From<PlatformId> for EventSource {
    fn from(platform: PlatformId) -> Self {
        match platform {
            PlatformId::Twitch => Self::Twitch,
            PlatformId::YouTube => Self::YouTube,
            PlatformId::Kick => Self::Kick,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod from_platform_id {
        use super::*;

        #[test]
        fn serializes_with_platform_wire_spelling_for_every_platform() {
            for platform in PlatformId::ALL {
                assert_eq!(
                    serde_json::to_value(EventSource::from(platform)).unwrap(),
                    serde_json::json!(platform.as_str()),
                    "{platform:?}"
                );
            }
        }
    }

    mod to_platform_id {
        use super::*;

        #[test]
        fn inverts_from_platform_id_for_every_platform() {
            for platform in PlatformId::ALL {
                assert_eq!(EventSource::from(platform).to_platform_id(), Some(platform));
            }
        }

        #[rstest]
        fn returns_none_for_non_platform_source(
            #[values(
                EventSource::Core,
                EventSource::Rhai,
                EventSource::Http,
                EventSource::Obs,
                EventSource::VTube,
                EventSource::Discord,
                EventSource::Midi,
                EventSource::Hotkey,
                EventSource::Timer,
                EventSource::Server,
                EventSource::Audio,
                EventSource::Donation
            )]
            source: EventSource,
        ) {
            assert_eq!(source.to_platform_id(), None);
        }
    }

    mod as_str {
        use super::*;

        #[test]
        fn matches_serde_spelling_for_every_source() {
            for source in EventSource::ALL {
                assert_eq!(
                    serde_json::to_value(source).unwrap(),
                    serde_json::json!(source.as_str()),
                    "{source:?}"
                );
            }
        }
    }

    mod from_str {
        use super::*;

        #[test]
        fn parses_as_str_spelling_for_every_source() {
            for source in EventSource::ALL {
                assert_eq!(source.as_str().parse::<EventSource>().ok(), Some(source));
            }
        }

        #[rstest]
        #[case::capitalized("Twitch")]
        #[case::empty("")]
        fn refuses_spelling_outside_roster(#[case] spelling: &str) {
            assert_eq!(
                spelling.parse::<EventSource>(),
                Err(UnknownEventSource(spelling.to_owned()))
            );
        }
    }
}
