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
