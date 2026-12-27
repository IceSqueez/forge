use serde::{Deserialize, Serialize};

use crate::voice::{EngineId, TtsVoice, VoiceId};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AliasId(String);

impl AliasId {
    pub fn generate() -> Self {
        Self(ulid::Ulid::generate().to_string())
    }

    pub fn from_string(id: String) -> Self {
        Self(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AliasState {
    Active,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceAlias {
    pub id: AliasId,
    pub alias_key: String,
    pub viewer_name: String,
    pub engine_id: EngineId,
    pub voice_id: VoiceId,
    pub pitch_semitones: Option<f32>,
    pub rate_multiplier: Option<f32>,
    pub state: AliasState,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AssignmentStrategy {
    #[default]
    DeterministicByName,
    Random,
    Single {
        voice_id: VoiceId,
        engine_id: EngineId,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IgnoreProfile {
    pub excluded_voice_ids: Vec<VoiceId>,
    pub excluded_locales: Vec<String>,
}

fn normalized_locale(locale: &str) -> String {
    locale.trim().replace('_', "-").to_lowercase()
}

fn primary_subtag(normalized: &str) -> &str {
    normalized.split('-').next().unwrap_or(normalized)
}

fn locales_overlap(excluded: &str, voice: &str) -> bool {
    let excluded = normalized_locale(excluded);
    let voice = normalized_locale(voice);
    excluded == voice
        || ((!excluded.contains('-') || !voice.contains('-'))
            && primary_subtag(&excluded) == primary_subtag(&voice))
}

impl IgnoreProfile {
    pub fn is_eligible(&self, voice: &TtsVoice) -> bool {
        !self.excluded_voice_ids.contains(&voice.id)
            && !self
                .excluded_locales
                .iter()
                .any(|excluded| locales_overlap(excluded, &voice.locale))
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SynthesisDefaults {
    pub pitch_semitones: f32,
    pub rate_multiplier: f32,
}

impl Default for SynthesisDefaults {
    fn default() -> Self {
        Self {
            pitch_semitones: 0.0,
            rate_multiplier: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde::Serialize;
    use serde::de::DeserializeOwned;

    use super::*;
    use crate::voice::VoiceGender;

    fn encode_and_reencode<T: Serialize + DeserializeOwned>(value: &T, wire: &str) -> [String; 2] {
        let decoded: T = serde_json::from_str(wire).unwrap();
        [
            serde_json::to_string(value).unwrap(),
            serde_json::to_string(&decoded).unwrap(),
        ]
    }

    mod stored_json_shape {
        use super::*;

        #[test]
        fn voice_alias_keeps_its_shape() {
            let alias = VoiceAlias {
                id: AliasId::from_string("01HWTEST".into()),
                alias_key: "123456".into(),
                viewer_name: "testviewer".into(),
                engine_id: EngineId("piper".into()),
                voice_id: VoiceId("uk_UA-ukrainian-medium".into()),
                pitch_semitones: Some(2.0),
                rate_multiplier: None,
                state: AliasState::Blocked,
            };
            let wire = r#"{"id":"01HWTEST","alias_key":"123456","viewer_name":"testviewer","engine_id":"piper","voice_id":"uk_UA-ukrainian-medium","pitch_semitones":2.0,"rate_multiplier":null,"state":"Blocked"}"#;
            assert_eq!(encode_and_reencode(&alias, wire), [wire, wire]);
        }

        #[rstest]
        #[case::deterministic_by_name(
            AssignmentStrategy::DeterministicByName,
            r#""DeterministicByName""#
        )]
        #[case::random(AssignmentStrategy::Random, r#""Random""#)]
        #[case::single(
            AssignmentStrategy::Single {
                voice_id: VoiceId("uk_UA-ukrainian-medium".into()),
                engine_id: EngineId("piper".into()),
            },
            r#"{"Single":{"voice_id":"uk_UA-ukrainian-medium","engine_id":"piper"}}"#
        )]
        fn assignment_strategy_keeps_its_shape(
            #[case] strategy: AssignmentStrategy,
            #[case] wire: &str,
        ) {
            assert_eq!(encode_and_reencode(&strategy, wire), [wire, wire]);
        }

        #[test]
        fn ignore_profile_keeps_its_shape() {
            let profile = IgnoreProfile {
                excluded_voice_ids: vec![VoiceId("boring".into())],
                excluded_locales: vec!["de-DE".into()],
            };
            let wire = r#"{"excluded_voice_ids":["boring"],"excluded_locales":["de-DE"]}"#;
            assert_eq!(encode_and_reencode(&profile, wire), [wire, wire]);
        }

        #[test]
        fn synthesis_defaults_keeps_its_shape() {
            let defaults = SynthesisDefaults {
                pitch_semitones: -1.5,
                rate_multiplier: 1.25,
            };
            let wire = r#"{"pitch_semitones":-1.5,"rate_multiplier":1.25}"#;
            assert_eq!(encode_and_reencode(&defaults, wire), [wire, wire]);
        }
    }

    mod ignore_profile {
        use super::*;

        fn voice(id: &str, locale: &str) -> TtsVoice {
            TtsVoice {
                id: VoiceId(id.into()),
                name: id.into(),
                locale: locale.into(),
                gender: VoiceGender::Neutral,
                engine_id: EngineId("piper".into()),
                is_neural: false,
                sample_rate_hint: 22_050,
            }
        }

        fn excluding_locale(locale: &str) -> IgnoreProfile {
            IgnoreProfile {
                excluded_voice_ids: Vec::new(),
                excluded_locales: vec![locale.into()],
            }
        }

        fn excluding_voice(id: &str) -> IgnoreProfile {
            IgnoreProfile {
                excluded_voice_ids: vec![VoiceId(id.into())],
                excluded_locales: Vec::new(),
            }
        }

        #[test]
        fn excludes_voice_by_id_regardless_of_locale() {
            assert!(!excluding_voice("boring").is_eligible(&voice("boring", "en-US")));
        }

        #[test]
        fn keeps_voice_with_other_id() {
            assert!(excluding_voice("boring").is_eligible(&voice("lively", "en-US")));
        }

        #[rstest]
        #[case::exact("de-DE")]
        #[case::underscore("de_DE")]
        #[case::swapped_case("DE-de")]
        #[case::lowercase("de-de")]
        #[case::padded(" de-DE ")]
        fn region_exclusion_matches_same_region_in_any_spelling(#[case] locale: &str) {
            assert!(!excluding_locale("de-DE").is_eligible(&voice("v", locale)));
        }

        #[rstest]
        #[case::lowercase("de")]
        #[case::uppercase("DE")]
        fn region_exclusion_matches_voice_reporting_only_language(#[case] locale: &str) {
            assert!(!excluding_locale("de-DE").is_eligible(&voice("v", locale)));
        }

        #[rstest]
        #[case::other_region("de-AT")]
        #[case::other_region_underscore("de_CH")]
        #[case::other_language("uk-UA")]
        #[case::longer_language("den-DE")]
        #[case::truncated_language("d")]
        #[case::empty("")]
        fn region_exclusion_spares_other_regions_and_languages(#[case] locale: &str) {
            assert!(excluding_locale("de-DE").is_eligible(&voice("v", locale)));
        }

        #[rstest]
        fn language_exclusion_matches_every_region_of_language(
            #[values("de", "DE")] excluded: &str,
            #[values("de", "de-DE", "de_AT", "DE-ch")] locale: &str,
        ) {
            assert!(!excluding_locale(excluded).is_eligible(&voice("v", locale)));
        }

        #[rstest]
        fn language_exclusion_spares_other_languages(
            #[values("de", "DE")] excluded: &str,
            #[values("deu-DE", "dev", "en-US")] locale: &str,
        ) {
            assert!(excluding_locale(excluded).is_eligible(&voice("v", locale)));
        }

        #[test]
        fn empty_locale_exclusion_excludes_nothing() {
            assert!(excluding_locale("").is_eligible(&voice("v", "en-US")));
        }
    }
}
