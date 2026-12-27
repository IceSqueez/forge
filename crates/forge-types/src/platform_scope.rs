use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::PlatformId;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformScope {
    #[default]
    Any,
    Only(BTreeSet<PlatformId>),
}

impl PlatformScope {
    pub fn matches(&self, platform: Option<PlatformId>) -> bool {
        match self {
            Self::Any => true,
            Self::Only(set) => platform.is_some_and(|p| set.contains(&p)),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn twitch_only() -> PlatformScope {
        PlatformScope::Only(BTreeSet::from([PlatformId::Twitch]))
    }

    #[rstest]
    #[case::platform_source(Some(PlatformId::Twitch))]
    #[case::platformless_source(None)]
    fn any_matches_every_source(#[case] platform: Option<PlatformId>) {
        assert!(PlatformScope::Any.matches(platform));
    }

    #[rstest]
    #[case::listed(Some(PlatformId::Twitch), true)]
    #[case::unlisted(Some(PlatformId::YouTube), false)]
    #[case::platformless_source(None, false)]
    fn only_matches_listed_platform(#[case] platform: Option<PlatformId>, #[case] expected: bool) {
        assert_eq!(twitch_only().matches(platform), expected);
    }

    #[rstest]
    #[case::any(PlatformScope::Any, serde_json::json!("any"))]
    #[case::only(twitch_only(), serde_json::json!({ "only": ["twitch"] }))]
    fn serializes_to_wire_shape(#[case] scope: PlatformScope, #[case] wire: serde_json::Value) {
        assert_eq!(
            (
                serde_json::to_value(&scope).unwrap(),
                serde_json::from_value::<PlatformScope>(wire.clone()).unwrap()
            ),
            (wire, scope)
        );
    }
}
