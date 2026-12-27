use std::fmt;
use std::str::FromStr;

use forge_speech_types::LanguageCode;
use lingua::{IsoCode639_1, LanguageDetectorBuilder};

const MINIMUM_CONFIDENCE: f64 = 0.65;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DetectionOutcome {
    Detected {
        language: LanguageCode,
        confidence: f64,
    },
    Inconclusive,
}

pub struct LanguageDetector {
    candidates: Vec<LanguageCode>,
    inner: lingua::LanguageDetector,
}

impl LanguageDetector {
    pub fn new(candidates: &[LanguageCode]) -> Option<Self> {
        let mut accepted = Vec::with_capacity(candidates.len());
        let mut iso_codes = Vec::with_capacity(candidates.len());

        for candidate in candidates {
            let Ok(iso_code) = IsoCode639_1::from_str(&candidate.to_string()) else {
                continue;
            };
            if iso_codes.contains(&iso_code) {
                continue;
            }
            iso_codes.push(iso_code);
            accepted.push(*candidate);
        }

        if iso_codes.len() < 2 {
            return None;
        }

        let inner = LanguageDetectorBuilder::from_iso_codes_639_1(&iso_codes)
            .with_preloaded_language_models()
            .build();

        Some(Self {
            candidates: accepted,
            inner,
        })
    }

    pub fn detect(&self, text: &str) -> DetectionOutcome {
        if text.trim().is_empty() {
            return DetectionOutcome::Inconclusive;
        }

        let Some((language, confidence)) = self
            .inner
            .compute_language_confidence_values(text)
            .into_iter()
            .next()
        else {
            return DetectionOutcome::Inconclusive;
        };

        if confidence < MINIMUM_CONFIDENCE {
            return DetectionOutcome::Inconclusive;
        }

        match LanguageCode::from_locale(&language.iso_code_639_1().to_string()) {
            Some(language) => DetectionOutcome::Detected {
                language,
                confidence,
            },
            None => DetectionOutcome::Inconclusive,
        }
    }
}

impl fmt::Debug for LanguageDetector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LanguageDetector")
            .field("candidates", &self.candidates)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn code(locale: &str) -> LanguageCode {
        LanguageCode::from_locale(locale).unwrap()
    }

    fn en_uk_ru() -> LanguageDetector {
        LanguageDetector::new(&[code("en"), code("uk"), code("ru")]).unwrap()
    }

    mod new {
        use super::*;

        #[rstest]
        #[case::no_candidates(vec![])]
        #[case::single_candidate(vec![code("en")])]
        #[case::duplicate_candidate(vec![code("en"), code("en")])]
        #[case::two_uncompiled_candidates(vec![code("de"), code("fr")])]
        #[case::one_compiled_candidate(vec![code("en"), code("de")])]
        fn returns_none_without_two_distinct_compiled_candidates(
            #[case] candidates: Vec<LanguageCode>,
        ) {
            assert!(LanguageDetector::new(&candidates).is_none());
        }
    }

    mod detect {
        use super::*;

        #[rstest]
        #[case::ukrainian("добрий вечір, як ваші справи сьогодні", "uk")]
        #[case::english("good evening everyone, how is the stream going", "en")]
        #[case::russian("добрый вечер, как ваши дела сегодня", "ru")]
        fn reports_language_above_confidence_floor(#[case] text: &str, #[case] expected: &str) {
            let DetectionOutcome::Detected {
                language,
                confidence,
            } = en_uk_ru().detect(text)
            else {
                panic!("{text:?} must be detected");
            };
            assert_eq!(
                (
                    language.to_string().as_str(),
                    confidence >= MINIMUM_CONFIDENCE
                ),
                (expected, true),
                "confidence {confidence}"
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::mixed_whitespace("\n\t ")]
        #[case::punctuation("!!! ???")]
        #[case::emoji("🎉🎉🎉")]
        fn returns_inconclusive_when_text_carries_no_words(#[case] text: &str) {
            assert_eq!(en_uk_ru().detect(text), DetectionOutcome::Inconclusive);
        }

        #[rstest]
        #[case::ok("ок")]
        #[case::yes("да")]
        #[case::go("го")]
        #[case::cool("круто")]
        #[case::dont_know("не знаю")]
        fn returns_inconclusive_when_token_is_shared_between_candidates(#[case] text: &str) {
            assert_eq!(en_uk_ru().detect(text), DetectionOutcome::Inconclusive);
        }
    }
}
