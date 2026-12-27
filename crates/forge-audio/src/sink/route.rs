use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::AudioError;

const ROUTE_LOCAL: &str = "local";
const ROUTE_OVERLAY: &str = "overlay";
const ROUTE_BOTH: &str = "both";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioRoute {
    #[default]
    Local,
    Overlay,
    Both,
}

impl AudioRoute {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => ROUTE_LOCAL,
            Self::Overlay => ROUTE_OVERLAY,
            Self::Both => ROUTE_BOTH,
        }
    }

    pub fn plays_local(self) -> bool {
        matches!(self, Self::Local | Self::Both)
    }

    pub fn plays_overlay(self) -> bool {
        matches!(self, Self::Overlay | Self::Both)
    }
}

impl fmt::Display for AudioRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AudioRoute {
    type Err = AudioError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let candidate = s.trim();
        for route in [Self::Local, Self::Overlay, Self::Both] {
            if candidate.eq_ignore_ascii_case(route.as_str()) {
                return Ok(route);
            }
        }
        Err(AudioError::UnknownRoute(s.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::local(AudioRoute::Local, (true, false))]
    #[case::overlay(AudioRoute::Overlay, (false, true))]
    #[case::both(AudioRoute::Both, (true, true))]
    fn route_composes_exactly_legs_it_names(
        #[case] route: AudioRoute,
        #[case] expected_legs: (bool, bool),
    ) {
        assert_eq!((route.plays_local(), route.plays_overlay()), expected_legs);
    }

    #[test]
    fn default_route_plays_locally_only() {
        assert_eq!(AudioRoute::default(), AudioRoute::Local);
    }

    mod parse {
        use super::*;

        #[rstest]
        #[case::local("local", AudioRoute::Local)]
        #[case::overlay("overlay", AudioRoute::Overlay)]
        #[case::both("both", AudioRoute::Both)]
        #[case::upper_case("LOCAL", AudioRoute::Local)]
        #[case::title_case("Overlay", AudioRoute::Overlay)]
        #[case::padded("  both\n", AudioRoute::Both)]
        fn accepts_canonical_spelling_regardless_of_case_or_padding(
            #[case] text: &str,
            #[case] expected: AudioRoute,
        ) {
            assert_eq!(text.parse::<AudioRoute>().ok(), Some(expected));
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::truncated("loca")]
        #[case::two_words("local overlay")]
        #[case::joined_words("localoverlay")]
        #[case::none("none")]
        #[case::remote("remote")]
        fn rejects_unknown_word_echoing_raw_input(#[case] bad: &str) {
            let err = bad.parse::<AudioRoute>().unwrap_err();

            assert!(
                matches!(&err, AudioError::UnknownRoute(raw) if raw == bad),
                "got {err:?}"
            );
        }
    }

    #[rstest]
    #[case::local(AudioRoute::Local)]
    #[case::overlay(AudioRoute::Overlay)]
    #[case::both(AudioRoute::Both)]
    fn serializes_under_spelling_it_parses(#[case] route: AudioRoute) {
        let json = serde_json::to_string(&route).unwrap();

        assert_eq!(json, format!("\"{route}\""));
    }

    #[rstest]
    #[case::local(AudioRoute::Local)]
    #[case::overlay(AudioRoute::Overlay)]
    #[case::both(AudioRoute::Both)]
    fn round_trips_through_display(#[case] route: AudioRoute) {
        assert_eq!(route.to_string().parse::<AudioRoute>().unwrap(), route);
    }
}
