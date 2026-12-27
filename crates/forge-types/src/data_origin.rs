use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::platform::PlatformId;

const LOCAL_LABEL: &str = "local";
const UNATTRIBUTED_LABEL: &str = "unattributed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DataOrigin {
    Platform(PlatformId),
    Local,
    #[default]
    Unattributed,
}

impl DataOrigin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Platform(platform) => platform.as_str(),
            Self::Local => LOCAL_LABEL,
            Self::Unattributed => UNATTRIBUTED_LABEL,
        }
    }

    pub fn is_erased_with(self, platform: PlatformId) -> bool {
        matches!(self, Self::Unattributed) || self == Self::Platform(platform)
    }

    pub fn from_label(raw: &str) -> Option<Self> {
        match raw {
            LOCAL_LABEL => Some(Self::Local),
            UNATTRIBUTED_LABEL => Some(Self::Unattributed),
            platform => PlatformId::from_canonical(platform).map(Self::Platform),
        }
    }
}

impl Serialize for DataOrigin {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for DataOrigin {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::from_label(&raw)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown data origin `{raw}`")))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn every_origin_round_trips_through_its_storage_label() {
        let origins = PlatformId::ALL
            .map(DataOrigin::Platform)
            .into_iter()
            .chain([DataOrigin::Local, DataOrigin::Unattributed]);
        for origin in origins {
            let json = serde_json::to_string(&origin).unwrap();

            assert_eq!(
                (
                    json.clone(),
                    serde_json::from_str::<DataOrigin>(&json).unwrap()
                ),
                (format!("\"{}\"", origin.as_str()), origin)
            );
        }
    }

    mod from_label {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::capitalized_platform("Twitch")]
        #[case::uppercase_local("LOCAL")]
        #[case::padded_local(" local")]
        #[case::removed_platform("trovo")]
        #[case::event_source_name("core")]
        fn rejects_non_canonical_label(#[case] raw: &str) {
            assert_eq!(DataOrigin::from_label(raw), None);
        }
    }

    mod deserialize {
        use super::*;

        #[test]
        fn rejects_non_canonical_label() {
            assert!(serde_json::from_str::<DataOrigin>("\"Twitch\"").is_err());
        }
    }

    mod is_erased_with {
        use super::*;

        #[rstest]
        #[case::own_platform(DataOrigin::Platform(PlatformId::Kick), true)]
        #[case::other_platform(DataOrigin::Platform(PlatformId::Twitch), false)]
        #[case::unattributed(DataOrigin::Unattributed, true)]
        #[case::local(DataOrigin::Local, false)]
        fn reports_erasure_for_kick(#[case] origin: DataOrigin, #[case] erased: bool) {
            assert_eq!(origin.is_erased_with(PlatformId::Kick), erased);
        }
    }
}
