use std::collections::HashMap;

use crate::provider::{EmoteSource, PRECEDENCE, ProviderEmote};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmoteCatalog {
    images: HashMap<String, String>,
}

impl EmoteCatalog {
    pub(crate) fn from_sources<'a>(
        layer: impl Fn(EmoteSource) -> Option<&'a [ProviderEmote]>,
    ) -> Self {
        let mut images = HashMap::new();
        for source in PRECEDENCE {
            for emote in layer(source).unwrap_or_default() {
                images
                    .entry(emote.code.clone())
                    .or_insert_with(|| emote.url.clone());
            }
        }
        Self { images }
    }

    pub fn image(&self, code: &str) -> Option<&str> {
        self.images.get(code).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use rstest::rstest;

    use super::*;

    fn url_of(source: EmoteSource) -> String {
        format!("https://cdn.example/{source:?}")
    }

    fn layer(code: &str, source: EmoteSource) -> Vec<ProviderEmote> {
        vec![ProviderEmote {
            code: code.to_owned(),
            url: url_of(source),
        }]
    }

    fn catalog_of(layers: &HashMap<EmoteSource, Vec<ProviderEmote>>) -> EmoteCatalog {
        EmoteCatalog::from_sources(|source| layers.get(&source).map(Vec::as_slice))
    }

    #[rstest]
    #[case::seven_tv_channel(0, EmoteSource::SevenTvChannel)]
    #[case::better_ttv_channel(1, EmoteSource::BetterTtvChannel)]
    #[case::franker_face_z_channel(2, EmoteSource::FrankerFaceZChannel)]
    #[case::seven_tv_global(3, EmoteSource::SevenTvGlobal)]
    #[case::better_ttv_global(4, EmoteSource::BetterTtvGlobal)]
    #[case::franker_face_z_global(5, EmoteSource::FrankerFaceZGlobal)]
    fn shared_code_takes_image_of_strongest_source_present(
        #[case] strongest: usize,
        #[case] source: EmoteSource,
    ) {
        let order = [
            EmoteSource::SevenTvChannel,
            EmoteSource::BetterTtvChannel,
            EmoteSource::FrankerFaceZChannel,
            EmoteSource::SevenTvGlobal,
            EmoteSource::BetterTtvGlobal,
            EmoteSource::FrankerFaceZGlobal,
        ];
        let layers: HashMap<_, _> = order[strongest..]
            .iter()
            .map(|weaker| (*weaker, layer("KEKW", *weaker)))
            .collect();

        assert_eq!(
            catalog_of(&layers).image("KEKW"),
            Some(url_of(source).as_str())
        );
    }

    #[test]
    fn codes_differing_only_in_case_stay_separate_emotes() {
        let layers = HashMap::from([
            (
                EmoteSource::SevenTvGlobal,
                layer("KEKW", EmoteSource::SevenTvGlobal),
            ),
            (
                EmoteSource::BetterTtvChannel,
                layer("kekw", EmoteSource::BetterTtvChannel),
            ),
        ]);
        let catalog = catalog_of(&layers);

        assert_eq!(
            (
                catalog.image("KEKW"),
                catalog.image("kekw"),
                catalog.image("Kekw")
            ),
            (
                Some(url_of(EmoteSource::SevenTvGlobal).as_str()),
                Some(url_of(EmoteSource::BetterTtvChannel).as_str()),
                None
            )
        );
    }

    #[test]
    fn duplicate_code_in_one_source_keeps_first_listing() {
        let layers = HashMap::from([(
            EmoteSource::SevenTvChannel,
            vec![
                ProviderEmote {
                    code: "KEKW".to_owned(),
                    url: "https://cdn.example/first".to_owned(),
                },
                ProviderEmote {
                    code: "KEKW".to_owned(),
                    url: "https://cdn.example/second".to_owned(),
                },
            ],
        )]);

        assert_eq!(
            catalog_of(&layers).image("KEKW"),
            Some("https://cdn.example/first")
        );
    }
}
