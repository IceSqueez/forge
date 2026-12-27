use std::collections::HashMap;
use std::sync::Arc;

use forge_types::BadgeImage;

use crate::error::TwitchError;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::helix_envelope::rows;

const GLOBAL_BADGES_PATH: &str = "/helix/chat/badges/global";
const CHANNEL_BADGES_PATH: &str = "/helix/chat/badges";
const BROADCASTER_PARAM: &str = "broadcaster_id";
const SET_ID_KEY: &str = "set_id";
const VERSION_ID_KEY: &str = "id";
const VERSIONS_KEY: &str = "versions";
const TITLE_KEY: &str = "title";
const IMAGE_KEY: &str = "image_url_2x";

type BadgeKey = (String, String);

#[derive(Default)]
pub(crate) struct BadgeCatalog {
    channel: HashMap<BadgeKey, BadgeImage>,
    global: HashMap<BadgeKey, BadgeImage>,
}

fn catalog_entries(response: &serde_json::Value) -> HashMap<BadgeKey, BadgeImage> {
    rows(response)
        .flat_map(|set| {
            let set_id = set[SET_ID_KEY].as_str().unwrap_or_default();
            set[VERSIONS_KEY]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(move |version| {
                    let version_id = version[VERSION_ID_KEY].as_str()?;
                    let url = version[IMAGE_KEY].as_str()?;
                    if set_id.is_empty() || url.is_empty() {
                        return None;
                    }
                    let title = version[TITLE_KEY].as_str().unwrap_or(set_id);
                    Some((
                        (set_id.to_owned(), version_id.to_owned()),
                        BadgeImage {
                            title: title.to_owned(),
                            url: url.to_owned(),
                        },
                    ))
                })
        })
        .collect()
}

impl BadgeCatalog {
    pub(crate) async fn fetch(
        helix: &Arc<dyn HelixTransport>,
        broadcaster_id: &str,
    ) -> Result<Self, TwitchError> {
        let global = helix
            .execute(HelixRequest::new(HelixMethod::Get, GLOBAL_BADGES_PATH))
            .await?;
        let channel = helix
            .execute(
                HelixRequest::new(HelixMethod::Get, CHANNEL_BADGES_PATH)
                    .query(BROADCASTER_PARAM, broadcaster_id),
            )
            .await?;
        Ok(Self {
            channel: catalog_entries(&channel),
            global: catalog_entries(&global),
        })
    }

    pub(crate) fn images_for(&self, message_badges: Option<&serde_json::Value>) -> Vec<BadgeImage> {
        message_badges
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|badge| {
                let key = (
                    badge[SET_ID_KEY].as_str()?.to_owned(),
                    badge[VERSION_ID_KEY].as_str()?.to_owned(),
                );
                self.channel
                    .get(&key)
                    .or_else(|| self.global.get(&key))
                    .cloned()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::MockTransport;
    use serde_json::json;

    const GLOBAL_SUB: &str = "https://static-cdn.jtvnw.net/badges/v1/global-sub/2";
    const CHANNEL_SUB: &str = "https://static-cdn.jtvnw.net/badges/v1/channel-sub/2";
    const GLOBAL_MOD: &str = "https://static-cdn.jtvnw.net/badges/v1/global-mod/2";

    fn set(set_id: &str, versions: serde_json::Value) -> serde_json::Value {
        json!({ "set_id": set_id, "versions": versions })
    }

    fn version(id: &str, title: &str, url: &str) -> serde_json::Value {
        json!({ "id": id, "title": title, "image_url_2x": url })
    }

    fn global_sets() -> serde_json::Value {
        json!({ "data": [
            set("subscriber", json!([version("0", "Subscriber", GLOBAL_SUB)])),
            set("moderator", json!([version("1", "Moderator", GLOBAL_MOD)])),
        ] })
    }

    fn channel_sets() -> serde_json::Value {
        json!({ "data": [
            set("subscriber", json!([version("0", "Channel Sub", CHANNEL_SUB)])),
        ] })
    }

    async fn fetched(
        responses: Vec<Result<serde_json::Value, TwitchError>>,
    ) -> (Arc<MockTransport>, Result<BadgeCatalog, TwitchError>) {
        let transport = Arc::new(MockTransport::returning_sequence(responses));
        let helix: Arc<dyn HelixTransport> = transport.clone();
        let catalog = BadgeCatalog::fetch(&helix, "1001").await;
        (transport, catalog)
    }

    fn badges(pairs: &[(&str, &str)]) -> serde_json::Value {
        pairs
            .iter()
            .map(|(set_id, id)| json!({ "set_id": set_id, "id": id }))
            .collect()
    }

    fn urls(images: Vec<BadgeImage>) -> Vec<String> {
        images.into_iter().map(|image| image.url).collect()
    }

    async fn loaded_catalog() -> BadgeCatalog {
        let (_, catalog) = fetched(vec![Ok(global_sets()), Ok(channel_sets())]).await;
        catalog.expect("both sets load")
    }

    async fn catalog_with_global(global: serde_json::Value) -> BadgeCatalog {
        let (_, catalog) = fetched(vec![Ok(global), Ok(json!({ "data": [] }))]).await;
        catalog.expect("both sets load")
    }

    fn refused() -> Result<serde_json::Value, TwitchError> {
        Err(TwitchError::Http {
            status: 500,
            body: String::new(),
        })
    }

    mod fetch {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn requests_global_set_first_without_query() {
            let (transport, _) = fetched(vec![Ok(global_sets()), Ok(channel_sets())]).await;

            assert_eq!(
                (transport.request(0).path, transport.request(0).query),
                (GLOBAL_BADGES_PATH, Vec::new())
            );
        }

        #[tokio::test]
        async fn requests_channel_set_second_for_broadcaster() {
            let (transport, _) = fetched(vec![Ok(global_sets()), Ok(channel_sets())]).await;

            assert_eq!(
                (transport.request(1).path, transport.request(1).query),
                (
                    CHANNEL_BADGES_PATH,
                    vec![(BROADCASTER_PARAM.to_owned(), "1001".to_owned())]
                )
            );
        }

        #[rstest]
        #[case::empty_set_id(set("", json!([version("1", "Nameless", GLOBAL_MOD)])), "")]
        #[case::empty_url(set("moderator", json!([version("1", "Moderator", "")])), "moderator")]
        #[case::missing_url(set("vip", json!([{ "id": "1", "title": "VIP" }])), "vip")]
        #[case::missing_version_id(
            set("partner", json!([{ "title": "Partner", "image_url_2x": GLOBAL_SUB }])),
            "partner"
        )]
        #[tokio::test]
        async fn drops_unusable_entry(#[case] entry: serde_json::Value, #[case] set_id: &str) {
            let catalog = catalog_with_global(json!({ "data": [entry] })).await;

            assert!(
                catalog
                    .images_for(Some(&badges(&[(set_id, "1")])))
                    .is_empty()
            );
        }

        #[tokio::test]
        async fn titles_untitled_entry_with_its_set_id() {
            let catalog = catalog_with_global(json!({ "data": [
                set("staff", json!([{ "id": "1", "image_url_2x": GLOBAL_SUB }])),
            ] }))
            .await;

            assert_eq!(
                catalog.images_for(Some(&badges(&[("staff", "1")]))),
                vec![BadgeImage {
                    title: "staff".to_owned(),
                    url: GLOBAL_SUB.to_owned()
                }]
            );
        }

        #[rstest]
        #[case::global_refused(vec![refused(), Ok(channel_sets())])]
        #[case::channel_refused(vec![Ok(global_sets()), refused()])]
        #[tokio::test]
        async fn fails_when_either_lookup_is_refused(
            #[case] responses: Vec<Result<serde_json::Value, TwitchError>>,
        ) {
            let (_, catalog) = fetched(responses).await;

            assert!(catalog.is_err());
        }
    }

    mod images_for {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn prefers_channel_badge_over_global_badge_of_same_version() {
            let catalog = loaded_catalog().await;

            assert_eq!(
                urls(catalog.images_for(Some(&badges(&[("subscriber", "0")])))),
                vec![CHANNEL_SUB]
            );
        }

        #[tokio::test]
        async fn keeps_message_badge_order() {
            let catalog = loaded_catalog().await;

            assert_eq!(
                urls(catalog.images_for(Some(&badges(&[("moderator", "1"), ("subscriber", "0")])))),
                vec![GLOBAL_MOD, CHANNEL_SUB]
            );
        }

        #[rstest]
        #[case::unknown_version(json!([{ "set_id": "subscriber", "id": "12" }]))]
        #[case::unknown_set(json!([{ "set_id": "vip", "id": "1" }]))]
        #[case::missing_version_id(json!([{ "set_id": "moderator" }]))]
        #[case::missing_set_id(json!([{ "id": "1" }]))]
        #[case::badge_not_object(json!(["moderator"]))]
        #[case::badges_not_array(json!({ "set_id": "moderator", "id": "1" }))]
        #[tokio::test]
        async fn skips_unreadable_or_unknown_badge(#[case] message_badges: serde_json::Value) {
            let catalog = loaded_catalog().await;

            assert!(catalog.images_for(Some(&message_badges)).is_empty());
        }

        #[tokio::test]
        async fn returns_empty_when_message_has_no_badges() {
            let catalog = loaded_catalog().await;

            assert!(catalog.images_for(None).is_empty());
        }
    }
}
